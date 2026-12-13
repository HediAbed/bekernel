#![allow(unsafe_code)]

use std::marker::PhantomData;
use std::mem::ManuallyDrop;
use std::pin::Pin;
use std::ptr::{self, NonNull};
use std::sync::atomic::{AtomicU16, AtomicU32};
use std::task::{Context, Poll, Waker};
use std::thread::{self, ThreadId};

use device_kit::GuestFault;
use wasmtime::{AsContext, Memory, SharedMemory, Store};

const ATOMIC_WORD_BYTES: usize = size_of::<u32>();
const ATOMIC_HALF_BYTES: usize = size_of::<u16>();
const CHUNK_BYTES: usize = 64 * 1024;

#[derive(Debug, thiserror::Error)]
#[error("the guest memory can grow ({minimum} to {maximum:?} pages), so its address would not stay valid")]
pub struct MemoryCanGrow {
    pub minimum: u64,
    pub maximum: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct GuestMemory {
    base: *mut u8,
    len: usize,
    keepalive: Option<SharedMemory>,
}

unsafe impl Send for GuestMemory {}
unsafe impl Sync for GuestMemory {}

fn fixed(minimum: u64, maximum: Option<u64>) -> Result<(), MemoryCanGrow> {
    if maximum == Some(minimum) { Ok(()) } else { Err(MemoryCanGrow { minimum, maximum }) }
}

impl GuestMemory {
    pub(crate) fn of_memory(memory: Memory, store: impl AsContext) -> Result<Self, MemoryCanGrow> {
        let ty = memory.ty(&store);
        fixed(ty.minimum(), ty.maximum())?;
        Ok(Self { base: memory.data_ptr(&store), len: memory.data_size(&store), keepalive: None })
    }

    pub fn of_shared(memory: &SharedMemory) -> Result<Self, MemoryCanGrow> {
        let ty = memory.ty();
        fixed(ty.minimum(), ty.maximum())?;
        let data = memory.data();
        Ok(Self { base: data.as_ptr().cast_mut().cast(), len: data.len(), keepalive: Some(memory.clone()) })
    }

    #[must_use]
    pub fn empty() -> Self {
        Self { base: NonNull::<u8>::dangling().as_ptr(), len: 0, keepalive: None }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.len
    }

    fn start_of(&self, address: u64, length: usize) -> Result<usize, GuestFault> {
        let fault = GuestFault { address, length };
        let start = usize::try_from(address).map_err(|_| fault)?;
        let end = start.checked_add(length).ok_or(fault)?;
        if end > self.len { Err(fault) } else { Ok(start) }
    }

    pub fn read(&self, address: u64, target: &mut [u8]) -> Result<(), GuestFault> {
        let start = self.start_of(address, target.len())?;
        unsafe { ptr::copy_nonoverlapping(self.base.add(start), target.as_mut_ptr(), target.len()) };
        Ok(())
    }

    pub fn write(&self, address: u64, bytes: &[u8]) -> Result<(), GuestFault> {
        let start = self.start_of(address, bytes.len())?;
        unsafe { ptr::copy_nonoverlapping(bytes.as_ptr(), self.base.add(start), bytes.len()) };
        Ok(())
    }

    pub fn read_chunks<E>(
        &self,
        address: u64,
        length: usize,
        mut sink: impl FnMut(&[u8]) -> Result<(), E>,
    ) -> Result<Result<(), E>, GuestFault> {
        self.start_of(address, length)?;
        let mut chunk = vec![0; length.min(CHUNK_BYTES)];
        let mut done = 0;
        while done < length {
            let count = (length - done).min(CHUNK_BYTES);
            self.read(address + done as u64, &mut chunk[..count])?;
            if let Err(error) = sink(&chunk[..count]) {
                return Ok(Err(error));
            }
            done += count;
        }
        Ok(Ok(()))
    }

    pub fn write_chunks<E>(
        &self,
        address: u64,
        length: usize,
        mut source: impl FnMut(&mut [u8]) -> Result<(), E>,
    ) -> Result<Result<(), E>, GuestFault> {
        self.start_of(address, length)?;
        let mut chunk = vec![0; length.min(CHUNK_BYTES)];
        let mut done = 0;
        while done < length {
            let count = (length - done).min(CHUNK_BYTES);
            if let Err(error) = source(&mut chunk[..count]) {
                return Ok(Err(error));
            }
            self.write(address + done as u64, &chunk[..count])?;
            done += count;
        }
        Ok(Ok(()))
    }

    fn atomic_at<A>(&self, address: u64, length: usize) -> Result<&A, GuestFault> {
        let start = self.start_of(address, length)?;
        let cell = unsafe { self.base.add(start) };
        if cell.cast::<A>().is_aligned() {
            Ok(unsafe { &*cell.cast::<A>() })
        } else {
            Err(GuestFault { address, length })
        }
    }

    pub fn word(&self, address: u64) -> Result<&AtomicU32, GuestFault> {
        self.atomic_at(address, ATOMIC_WORD_BYTES)
    }

    pub fn half_word(&self, address: u64) -> Result<&AtomicU16, GuestFault> {
        self.atomic_at(address, ATOMIC_HALF_BYTES)
    }

    #[must_use]
    pub fn shared(&self) -> Option<&SharedMemory> {
        self.keepalive.as_ref()
    }
}

pub type TaskFuture<'s> = Pin<Box<dyn Future<Output = wasmtime::Result<()>> + 's>>;

pub struct Fiber<'s> {
    future: TaskFuture<'s>,
}

impl std::fmt::Debug for Fiber<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Fiber")
    }
}

#[derive(Debug)]
pub struct FiberSet<'s, T: 'static> {
    store: NonNull<Store<T>>,
    scope: PhantomData<&'s mut Store<T>>,
    polls: u64,
}

impl<'s, T: 'static> FiberSet<'s, T> {
    pub fn new(store: &'s mut Store<T>) -> Self {
        Self { store: NonNull::from(store), scope: PhantomData, polls: 0 }
    }

    pub fn spawn(&mut self, start: impl FnOnce(&'s mut Store<T>) -> TaskFuture<'s>) -> Fiber<'s> {
        let store = unsafe { self.store.as_mut() };
        Fiber { future: start(store) }
    }

    #[must_use]
    pub fn polls(&self) -> u64 {
        self.polls
    }

    pub fn poll(&mut self, fiber: &mut Fiber<'s>) -> Poll<wasmtime::Result<()>> {
        self.polls += 1;
        let mut context = Context::from_waker(Waker::noop());
        fiber.future.as_mut().poll(&mut context)
    }
}

#[derive(Debug, thiserror::Error)]
#[error("a value bound to the thread that made it was used on another thread")]
pub struct WrongThread;

pub struct ThreadBound<T> {
    value: ManuallyDrop<T>,
    owner: ThreadId,
}

unsafe impl<T> Send for ThreadBound<T> {}

impl<T> std::fmt::Debug for ThreadBound<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ThreadBound")
    }
}

impl<T> ThreadBound<T> {
    pub fn new(value: T) -> Self {
        Self { value: ManuallyDrop::new(value), owner: thread::current().id() }
    }

    pub fn get_mut(&mut self) -> Result<&mut T, WrongThread> {
        if thread::current().id() == self.owner { Ok(&mut self.value) } else { Err(WrongThread) }
    }
}

impl<T> Drop for ThreadBound<T> {
    fn drop(&mut self) {
        if thread::current().id() == self.owner {
            unsafe { ManuallyDrop::drop(&mut self.value) };
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::Ordering;

    use wasmtime::{Engine, MemoryType};

    use super::*;

    fn memory(minimum: u32, maximum: u32) -> (Store<()>, Memory) {
        let mut store = Store::new(&Engine::default(), ());
        let memory = Memory::new(&mut store, MemoryType::new(minimum, Some(maximum)).unwrap()).unwrap();
        (store, memory)
    }

    fn fixed_guest() -> (Store<()>, GuestMemory) {
        let (store, memory) = memory(3, 3);
        let guest = GuestMemory::of_memory(memory, &store).unwrap();
        (store, guest)
    }

    #[test]
    fn memory_that_can_grow_is_refused_because_its_address_would_move() {
        let (store, memory) = memory(1, 2);
        assert!(GuestMemory::of_memory(memory, &store).is_err());
    }

    #[test]
    fn reads_and_writes_inside_the_memory_round_trip_and_outside_it_fault_even_on_overflow() {
        let (_store, guest) = fixed_guest();
        let last = u64::try_from(guest.len()).unwrap() - 2;
        guest.write(last, &[1, 2]).unwrap();
        let mut bytes = [0; 2];
        guest.read(last, &mut bytes).unwrap();
        assert_eq!(bytes, [1, 2]);
        assert!(guest.write(last + 1, &[1, 2]).is_err());
        assert!(guest.read(u64::MAX, &mut bytes).is_err());
        assert!(guest.read(u64::MAX - 1, &mut bytes).is_err());
    }

    #[test]
    fn atomic_words_need_their_natural_alignment() {
        let (_store, guest) = fixed_guest();
        guest.word(4).unwrap().store(7, Ordering::SeqCst);
        assert_eq!(guest.word(4).unwrap().load(Ordering::SeqCst), 7);
        assert!(guest.word(2).is_err());
        assert!(guest.half_word(2).is_ok());
        assert!(guest.half_word(1).is_err());
        assert!(guest.word(u64::try_from(guest.len()).unwrap()).is_err());
    }

    #[test]
    fn chunked_copies_cover_lengths_beyond_one_chunk_and_stop_at_the_first_error() {
        let (_store, guest) = fixed_guest();
        let length = CHUNK_BYTES * 2 + 5;
        let mut counter = 0_u8;
        guest
            .write_chunks(0, length, |target| {
                for byte in target {
                    *byte = counter;
                    counter = counter.wrapping_add(1);
                }
                Ok::<(), ()>(())
            })
            .unwrap()
            .unwrap();
        let mut seen = Vec::new();
        guest
            .read_chunks(0, length, |bytes| {
                seen.extend_from_slice(bytes);
                Ok::<(), ()>(())
            })
            .unwrap()
            .unwrap();
        assert_eq!(seen.len(), length);
        assert!(seen.iter().enumerate().all(|(index, byte)| *byte == u8::try_from(index % 256).unwrap()));
        let mut calls = 0;
        let outcome = guest.read_chunks(0, length, |_| {
            calls += 1;
            Err("stop")
        });
        assert_eq!((outcome.unwrap(), calls), (Err("stop"), 1));
        assert!(guest.read_chunks(0, guest.len() + 1, |_| Ok::<(), ()>(())).is_err());
    }

    #[test]
    fn a_detached_memory_has_no_bytes_but_accepts_empty_copies() {
        let empty = GuestMemory::empty();
        assert!(empty.read(0, &mut []).is_ok());
        assert!(empty.read(0, &mut [0]).is_err());
    }

    #[test]
    fn a_thread_bound_value_refuses_access_from_another_thread() {
        let mut bound = ThreadBound::new(5);
        assert_eq!(*bound.get_mut().unwrap(), 5);
        let outcome = thread::spawn(move || {
            let refused = bound.get_mut().is_err();
            std::mem::forget(bound);
            refused
        });
        assert!(outcome.join().unwrap());
    }
}

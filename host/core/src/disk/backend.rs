use std::cell::Cell;
use std::rc::Rc;

use device_block::{Backend, DiskFacts, Job, Started};

use super::segment::Segment;
use super::set::{Call, DiskSet};
use crate::platform::Env;

const DISK_LETTER_BASE: u8 = b'a';

pub type Finish = Rc<dyn Fn(u64, bool)>;

pub struct DiskBackend {
    env: Env,
    disks: Rc<DiskSet>,
    finish: Finish,
}

impl std::fmt::Debug for DiskBackend {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("DiskBackend").finish_non_exhaustive()
    }
}

impl DiskBackend {
    #[must_use]
    pub const fn new(env: Env, disks: Rc<DiskSet>, finish: Finish) -> Self {
        Self { env, disks, finish }
    }
}

fn failure_prefix(job: &Job<'_>) -> String {
    let letter = u8::try_from(job.device)
        .ok()
        .and_then(|device| DISK_LETTER_BASE.checked_add(device))
        .map_or('?', char::from);
    format!("[host] block: wd{letter} op {} @{}+{}", job.operation.code(), job.offset, job.bytes)
}

impl Backend for DiskBackend {
    fn facts(&mut self, device: u32) -> Option<DiskFacts> {
        self.disks.get(device).map(|disk| disk.facts())
    }

    fn guest_bytes(&mut self) -> u64 {
        self.env.guest.size()
    }

    fn start(&mut self, job: &Job<'_>) -> Started {
        let Some(disk) = self.disks.get(job.device) else { return Started::Failed };
        if !disk.supports(job.operation) {
            return Started::Unsupported;
        }
        let call = Call {
            operation: job.operation,
            offset: job.offset,
            bytes: job.bytes,
            segments: job.segments.iter().map(Segment::from_request).collect(),
        };
        let prefix = failure_prefix(job);
        let (request, finish) = (job.request, Rc::clone(&self.finish));
        let (env, runtime) = (self.env.clone(), Rc::clone(&self.env.runtime));
        let outcome = Rc::new(Cell::new(None));
        let parked = Rc::new(Cell::new(false));
        let (settle, wait) = (Rc::clone(&outcome), Rc::clone(&parked));
        env.executor.spawn(async move {
            let result = disk.perform(&call).await;
            let failed = result.is_err();
            if let Err(error) = result {
                runtime.log(&format!("{prefix}: {error}"));
            }
            if wait.get() {
                finish(request, failed);
            } else {
                settle.set(Some(failed));
            }
        });
        self.env.executor.run();
        match outcome.get() {
            Some(false) => Started::Done,
            Some(true) => Started::Failed,
            None => {
                parked.set(true);
                Started::Pending
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use device_block::Operation;

    use super::*;
    use crate::disk::data::{DataDiskRequest, open_data_disk};
    use crate::disk::opfs::ErrorSink;
    use crate::disk::set::Disk;
    use crate::platform::Support;
    use crate::tests::Fake;

    const GUEST_BYTES: usize = 1 << 16;
    const SOURCE: u64 = 4096;
    const REQUEST: u64 = 512;
    const WANTED: u64 = 64 * 1024 * 1024;

    fn template() -> Vec<u8> {
        let mut bytes = b"KWSPARS1".to_vec();
        bytes.extend_from_slice(&4096_u64.to_le_bytes());
        bytes.extend_from_slice(&4096_u32.to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes
    }

    struct Rig {
        fake: Rc<Fake>,
        env: Env,
        backend: DiskBackend,
        finished: Rc<RefCell<Vec<(u64, bool)>>>,
    }

    fn rig(support: Support) -> Rig {
        let fake = Fake::new(GUEST_BYTES);
        fake.support.set(support);
        let env = fake.env();
        let disks = Rc::new(DiskSet::default());
        let index = disks.reserve().unwrap();
        let on_error: ErrorSink = Rc::new(|_| {});
        let request = DataDiskRequest {
            template: template(),
            name: "d".to_owned(),
            version: "v".to_owned(),
            size: WANTED,
        };
        let disk = crate::tests::finished(&env.clone(), {
            let env = env.clone();
            async move { open_data_disk(&env, request, on_error).await.unwrap() }
        });
        disks.fill(index, disk);
        let done = Rc::new(RefCell::new(Vec::new()));
        let record = Rc::clone(&done);
        let finish: Finish = Rc::new(move |request, failed| record.borrow_mut().push((request, failed)));
        Rig { backend: DiskBackend::new(env.clone(), disks, finish), fake, env, finished: done }
    }

    fn job(device: u32, operation: Operation, offset: u64, segments: &[device_block::Segment]) -> Job<'_> {
        Job {
            device,
            operation,
            request: REQUEST,
            offset,
            bytes: segments.iter().map(|segment| segment.length).sum(),
            segments,
        }
    }

    const SEGMENT: [device_block::Segment; 1] = [device_block::Segment { address: SOURCE, length: 8 }];

    #[test]
    fn a_request_the_disk_can_answer_at_once_is_done_without_a_completion_later() {
        let mut rig = rig(Support::NoStorage);
        rig.fake.guest.borrow_mut()[usize::try_from(SOURCE).unwrap()..][..8].copy_from_slice(b"abcdefgh");
        assert_eq!(rig.backend.start(&job(0, Operation::Write, 0, &SEGMENT)), Started::Done);
        assert_eq!(rig.backend.start(&job(0, Operation::Flush, 0, &[])), Started::Done);
        assert!(rig.finished.borrow().is_empty());
    }

    #[test]
    fn a_request_that_has_to_wait_is_pending_and_finishes_through_the_completion_when_the_wait_ends() {
        let mut rig = rig(Support::Available);
        rig.fake.hold.set(true);
        assert_eq!(rig.backend.start(&job(0, Operation::Write, 0, &SEGMENT)), Started::Pending);
        assert!(rig.finished.borrow().is_empty());
        rig.fake.release_held();
        rig.env.executor.run();
        assert_eq!(*rig.finished.borrow(), [(REQUEST, false)]);
    }

    #[test]
    fn a_request_that_fails_at_once_is_failed_and_logged_with_the_disk_letter_operation_and_range() {
        let mut rig = rig(Support::Available);
        assert_eq!(rig.backend.start(&job(0, Operation::Write, 0, &SEGMENT)), Started::Done);
        rig.fake.fail_writes.set(true);
        assert_eq!(rig.backend.start(&job(0, Operation::Write, 8, &SEGMENT)), Started::Failed);
        assert!(rig.fake.log_text().contains("[host] block: wda op 1 @8+8: the disk is full"));
        assert!(rig.finished.borrow().is_empty());
    }

    #[test]
    fn a_request_that_fails_after_waiting_completes_as_failed_and_is_logged() {
        let mut rig = rig(Support::Available);
        rig.fake.hold.set(true);
        rig.fake.fail_writes.set(true);
        assert_eq!(rig.backend.start(&job(0, Operation::Write, 0, &SEGMENT)), Started::Pending);
        rig.fake.release_held();
        rig.env.executor.run();
        assert_eq!(*rig.finished.borrow(), [(REQUEST, true)]);
        assert!(rig.fake.log_text().contains("[host] block: wda op 1 @0+8: the disk is full"));
    }

    #[test]
    fn an_unknown_device_fails_and_has_no_facts_and_the_guest_size_is_the_memory_size() {
        let mut rig = rig(Support::NoStorage);
        assert_eq!(rig.backend.start(&job(5, Operation::Read, 0, &SEGMENT)), Started::Failed);
        assert_eq!(rig.backend.facts(5), None);
        assert_eq!(rig.backend.guest_bytes(), GUEST_BYTES as u64);
        let facts = rig.backend.facts(0).unwrap();
        assert_eq!((facts.size, facts.read_only, facts.flags), (WANTED, false, 14));
    }

    #[test]
    fn a_read_only_image_does_not_do_discards_and_a_flush_on_it_is_done() {
        let fake = Fake::new(GUEST_BYTES);
        let mut image = vec![0; 300_000];
        image[1024..1028].copy_from_slice(&0xe0f5_e1e2_u32.to_le_bytes());
        fake.serve(image);
        let env = fake.env();
        let disks = Rc::new(DiskSet::default());
        let index = disks.reserve().unwrap();
        let disk = crate::tests::finished(&env.clone(), {
            let env = env.clone();
            async move { crate::disk::layers::open_layer(&env, "http://h/l.erofs", 300_000).await.unwrap() }
        });
        assert!(matches!(disk, Disk::Http(_)));
        disks.fill(index, disk);
        let mut backend = DiskBackend::new(env, disks, Rc::new(|_, _| {}));
        assert_eq!(backend.start(&job(0, Operation::Discard, 0, &[])), Started::Unsupported);
        assert_eq!(backend.start(&job(0, Operation::WriteZeroes, 0, &[])), Started::Unsupported);
        assert_eq!(backend.start(&job(0, Operation::Flush, 0, &[])), Started::Done);
        assert_eq!(backend.start(&job(0, Operation::Read, 0, &SEGMENT)), Started::Done);
        assert_eq!(backend.facts(0).unwrap().flags & 1, 1);
    }
}

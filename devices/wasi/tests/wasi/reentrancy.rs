use device_kit::{GuestFault, Host};
use device_wasi::{Platform, Wasi};

use crate::support::{DATA, Fake, OUT, TABLE, machine, open};

const CONSOLE: u32 = 1;
const STDERR: u32 = 2;
const DESCRIPTOR_RECORD_BYTES: usize = 20;
const NESTED_TABLE: u32 = 0x300;
const NESTED_OUT: u32 = 0x380;

struct Reentering<'a> {
    wasi: &'a Wasi,
    inner: Fake,
    file: u32,
    descriptors_seen: Vec<usize>,
    nested_result: Option<u32>,
}

impl Host for Reentering<'_> {
    fn write_guest(&mut self, address: u64, bytes: &[u8]) -> Result<(), GuestFault> {
        self.inner.write_guest(address, bytes)
    }

    fn read_guest(&mut self, address: u64, target: &mut [u8]) -> Result<(), GuestFault> {
        self.inner.read_guest(address, target)
    }

    fn raise(&mut self) {
        self.inner.raise();
    }

    fn import_failed(&mut self) -> bool {
        self.inner.import_failed()
    }
}

impl Platform for Reentering<'_> {
    fn clock_ns(&mut self, clock: u32) -> u64 {
        self.inner.clock_ns(clock)
    }

    fn guest_bytes(&mut self) -> u64 {
        self.inner.guest_bytes()
    }

    fn console_write(&mut self, address: u32, length: u32) {
        if self.nested_result.is_none() {
            self.descriptors_seen.push(self.wasi.describe_descriptors().len());
            self.wasi.fd_close(self.file).unwrap();
            self.descriptors_seen.push(self.wasi.describe_descriptors().len());
            let nested = self.wasi.fd_write(&mut self.inner, STDERR, NESTED_TABLE, 1, NESTED_OUT);
            self.nested_result = Some(nested.map_or(1, |()| 0));
        }
        self.inner.console_write(address, length);
    }

    fn stderr_write(&mut self, address: u32, length: u32) {
        self.inner.stderr_write(address, length);
    }

    fn stdin_queued(&mut self) -> u64 {
        self.inner.stdin_queued()
    }

    fn stdin_read(&mut self, address: u32, length: u32) -> u32 {
        self.inner.stdin_read(address, length)
    }

    fn file_read(&mut self, file: u32, position: u64, address: u32, length: u32) {
        self.inner.file_read(file, position, address, length);
    }

    fn random_fill(&mut self, target: &mut [u8]) {
        self.inner.random_fill(target);
    }
}

#[test]
fn lets_a_sink_call_back_into_the_device_while_a_write_is_under_way() {
    let (wasi, mut fake) = machine(&[("initrd", b"x")]);
    let file = open(&wasi, &mut fake, "initrd");
    fake.put(DATA, b"abcd");
    fake.put_words(TABLE, &[DATA, 2, DATA + 2, 2]);
    fake.put_words(NESTED_TABLE, &[DATA, 1]);
    let mut host =
        Reentering { wasi: &wasi, inner: fake, file, descriptors_seen: Vec::new(), nested_result: None };
    wasi.fd_write(&mut host, CONSOLE, TABLE, 2, OUT).unwrap();
    assert_eq!(host.descriptors_seen, [5 * DESCRIPTOR_RECORD_BYTES, 4 * DESCRIPTOR_RECORD_BYTES]);
    assert_eq!(host.nested_result, Some(0));
    assert_eq!(host.inner.stderr, b"a");
    assert_eq!(host.inner.console, [b"ab".to_vec(), b"cd".to_vec()]);
    assert_eq!(host.inner.word(OUT), 4);
}

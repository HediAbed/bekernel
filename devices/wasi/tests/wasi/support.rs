use device_kit::fake::FakeHost;
use device_kit::{GuestFault, Host};
use device_wasi::{Platform, Wasi};

pub const MEMORY_BYTES: usize = 0x20000;
pub const TABLE: u32 = 0x100;
pub const OUT: u32 = 0x200;
pub const DATA: u32 = 0x1000;

#[derive(Debug)]
pub struct Fake {
    pub host: FakeHost,
    pub console: Vec<Vec<u8>>,
    pub stderr: Vec<u8>,
    pub stdin: Vec<u8>,
    pub files: Vec<Vec<u8>>,
    pub now: u64,
    pub clocks_read: Vec<u32>,
    pub random_requests: Vec<usize>,
    pub entropy: u8,
}

impl Fake {
    pub fn new() -> Self {
        Self {
            host: FakeHost::with_memory(MEMORY_BYTES),
            console: Vec::new(),
            stderr: Vec::new(),
            stdin: Vec::new(),
            files: Vec::new(),
            now: 0,
            clocks_read: Vec::new(),
            random_requests: Vec::new(),
            entropy: 0,
        }
    }

    pub fn put(&mut self, address: u32, bytes: &[u8]) {
        self.host.write_guest(u64::from(address), bytes).unwrap();
    }

    pub fn put_words(&mut self, address: u32, words: &[u32]) {
        let bytes: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        self.put(address, &bytes);
    }

    pub fn get(&self, address: u32, length: usize) -> Vec<u8> {
        let start = usize::try_from(address).unwrap();
        self.host.memory[start..start + length].to_vec()
    }

    pub fn word(&self, address: u32) -> u32 {
        u32::from_le_bytes(self.get(address, 4).try_into().unwrap())
    }

    pub fn snapshot(&self) -> Vec<u8> {
        self.host.memory.clone()
    }

    pub fn past_the_end(&self) -> u32 {
        u32::try_from(self.host.memory.len()).unwrap()
    }
}

fn clamped(memory: &[u8], address: u32, length: u32) -> Vec<u8> {
    let start = usize::try_from(address).unwrap().min(memory.len());
    let end = (start + usize::try_from(length).unwrap()).min(memory.len());
    memory[start..end].to_vec()
}

impl Host for Fake {
    fn write_guest(&mut self, address: u64, bytes: &[u8]) -> Result<(), GuestFault> {
        self.host.write_guest(address, bytes)
    }

    fn read_guest(&mut self, address: u64, target: &mut [u8]) -> Result<(), GuestFault> {
        self.host.read_guest(address, target)
    }

    fn raise(&mut self) {
        self.host.raise();
    }

    fn import_failed(&mut self) -> bool {
        self.host.import_failed()
    }
}

impl Platform for Fake {
    fn clock_ns(&mut self, clock: u32) -> u64 {
        self.clocks_read.push(clock);
        self.now
    }

    fn guest_bytes(&mut self) -> u64 {
        u64::try_from(self.host.memory.len()).unwrap()
    }

    fn console_write(&mut self, address: u32, length: u32) {
        self.console.push(clamped(&self.host.memory, address, length));
    }

    fn stderr_write(&mut self, address: u32, length: u32) {
        self.stderr.extend_from_slice(&clamped(&self.host.memory, address, length));
    }

    fn stdin_queued(&mut self) -> u64 {
        u64::try_from(self.stdin.len()).unwrap()
    }

    fn stdin_read(&mut self, address: u32, length: u32) -> u32 {
        let taken = self.stdin.len().min(usize::try_from(length).unwrap());
        let bytes: Vec<u8> = self.stdin.drain(..taken).collect();
        self.put(address, &bytes);
        u32::try_from(taken).unwrap()
    }

    fn file_read(&mut self, file: u32, position: u64, address: u32, length: u32) {
        let start = usize::try_from(position).unwrap();
        let end = start + usize::try_from(length).unwrap();
        let bytes = self.files[usize::try_from(file).unwrap()][start..end].to_vec();
        self.put(address, &bytes);
    }

    fn random_fill(&mut self, target: &mut [u8]) {
        self.random_requests.push(target.len());
        for byte in target {
            self.entropy = self.entropy.wrapping_add(1);
            *byte = self.entropy;
        }
    }
}

pub fn setup_bytes(arguments: &[&[u8]], files: &[(&str, u64)]) -> Vec<u8> {
    let mut bytes = u32::try_from(arguments.len()).unwrap().to_le_bytes().to_vec();
    for argument in arguments {
        bytes.extend_from_slice(&u32::try_from(argument.len()).unwrap().to_le_bytes());
        bytes.extend_from_slice(argument);
    }
    bytes.extend_from_slice(&u32::try_from(files.len()).unwrap().to_le_bytes());
    for (name, length) in files {
        bytes.extend_from_slice(&u32::try_from(name.len()).unwrap().to_le_bytes());
        bytes.extend_from_slice(name.as_bytes());
        bytes.extend_from_slice(&length.to_le_bytes());
    }
    bytes
}

pub fn wasi(arguments: &[&[u8]], files: &[(&str, u64)]) -> Wasi {
    Wasi::from_setup(&setup_bytes(arguments, files)).unwrap()
}

pub fn machine(files: &[(&str, &[u8])]) -> (Wasi, Fake) {
    let lengths: Vec<(&str, u64)> =
        files.iter().map(|(name, data)| (*name, u64::try_from(data.len()).unwrap())).collect();
    let mut fake = Fake::new();
    fake.files = files.iter().map(|(_, data)| data.to_vec()).collect();
    (wasi(&[b"vmlinux\0"], &lengths), fake)
}

pub fn open(wasi: &Wasi, fake: &mut Fake, path: &str) -> u32 {
    fake.put(DATA + 0x800, path.as_bytes());
    let length = u32::try_from(path.len()).unwrap();
    wasi.path_open(fake, 3, DATA + 0x800, length, 0, OUT).unwrap();
    fake.word(OUT)
}

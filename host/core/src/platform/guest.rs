pub trait Guest {
    fn size(&self) -> u64;
    fn store(&self, address: u64, bytes: &[u8]);
    fn load(&self, address: u64, target: &mut [u8]);
    fn zero(&self, address: u64, length: usize);
}

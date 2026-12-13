use crate::task::Completion;

pub trait Runtime {
    fn now_ms(&self) -> u64;
    fn random(&self, target: &mut [u8]);
    fn sleep(&self, milliseconds: u64) -> Completion<()>;
    fn log(&self, message: &str);
}

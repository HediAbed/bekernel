use rustix::io::Errno;
use rustix::rand::{GetRandomFlags, getrandom};

pub fn fill(target: &mut [u8]) -> Result<(), Errno> {
    let mut filled = 0;
    while filled < target.len() {
        filled += getrandom(&mut target[filled..], GetRandomFlags::empty())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_large_buffer_is_filled_completely_with_varying_bytes() {
        let mut bytes = vec![0_u8; 300_000];
        fill(&mut bytes).unwrap();
        assert!(bytes.iter().any(|byte| *byte != 0));
        assert!(bytes[bytes.len() - 64..].iter().any(|byte| *byte != 0));
        fill(&mut []).unwrap();
    }
}

use crate::descriptors::{Descriptor, OpenFile};
use crate::error::WasiError;
use crate::iovec::{self, Flow, Iovec};
use crate::memory::require;
use crate::platform::{Checked, Platform};
use crate::wasi::Wasi;

#[derive(Debug, Clone, Copy)]
enum Sink {
    Console,
    Stderr,
}

impl Sink {
    fn write(self, host: &mut impl Platform, iovec: Iovec) -> Result<u32, WasiError> {
        if iovec.length == 0 {
            return Ok(0);
        }
        match self {
            Self::Console => host.checked_console_write(iovec.address, iovec.length)?,
            Self::Stderr => host.checked_stderr_write(iovec.address, iovec.length)?,
        }
        Ok(iovec.length)
    }
}

fn read_stdin<H: Platform>(host: &mut H, table: u32, count: u32) -> Result<u32, WasiError> {
    let mut total: u32 = 0;
    iovec::walk(host, table, count, |host, iovec| {
        require(host, u64::from(iovec.address), u64::from(iovec.length))?;
        let got = host.checked_stdin_read(iovec.address, iovec.length)?;
        total = total.wrapping_add(got);
        Ok(if got < iovec.length { Flow::Stop } else { Flow::Continue })
    })?;
    if total == 0 && count != 0 { Err(WasiError::WouldBlock) } else { Ok(total) }
}

fn read_file<H: Platform>(
    host: &mut H,
    file: &mut OpenFile,
    table: u32,
    count: u32,
) -> Result<u32, WasiError> {
    let mut total: u32 = 0;
    iovec::walk(host, table, count, |host, iovec| {
        require(host, u64::from(iovec.address), u64::from(iovec.length))?;
        let take = u64::from(iovec.length).min(file.remaining());
        let taken = u32::try_from(take).unwrap_or(iovec.length);
        if taken > 0 {
            host.checked_file_read(file.index, file.position, iovec.address, taken)?;
            file.position += take;
            total = total.wrapping_add(taken);
        }
        Ok(if taken < iovec.length { Flow::Stop } else { Flow::Continue })
    })?;
    Ok(total)
}

impl Wasi {
    pub fn fd_write<H: Platform>(
        &self,
        host: &mut H,
        descriptor: u32,
        table: u32,
        count: u32,
        written_at: u32,
    ) -> Result<(), WasiError> {
        let sink = match self.descriptor(descriptor) {
            Some(Descriptor::Stdout) => Sink::Console,
            Some(Descriptor::Stderr) => Sink::Stderr,
            _ => return Err(WasiError::BadDescriptor),
        };
        let mut total: u32 = 0;
        iovec::walk(host, table, count, |host, iovec| {
            total = total.wrapping_add(sink.write(host, iovec)?);
            Ok(Flow::Continue)
        })?;
        Ok(host.write_guest(u64::from(written_at), &total.to_le_bytes())?)
    }

    pub fn fd_read<H: Platform>(
        &self,
        host: &mut H,
        descriptor: u32,
        table: u32,
        count: u32,
        read_at: u32,
    ) -> Result<(), WasiError> {
        let total = match self.descriptor(descriptor) {
            Some(Descriptor::Stdin) => read_stdin(host, table, count)?,
            Some(Descriptor::File(mut file)) => {
                let result = read_file(host, &mut file, table, count);
                self.descriptors.borrow_mut().set_position(descriptor, file.position);
                result?
            }
            _ => return Err(WasiError::BadDescriptor),
        };
        Ok(host.write_guest(u64::from(read_at), &total.to_le_bytes())?)
    }
}

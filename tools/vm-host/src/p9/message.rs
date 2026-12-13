use super::wire::Writer;

pub const TSTATFS: u8 = 8;
pub const RSTATFS: u8 = TSTATFS + 1;
pub const TLOPEN: u8 = 12;
pub const RLOPEN: u8 = TLOPEN + 1;
pub const TLCREATE: u8 = 14;
pub const RLCREATE: u8 = TLCREATE + 1;
pub const TSYMLINK: u8 = 16;
pub const RSYMLINK: u8 = TSYMLINK + 1;
pub const TMKNOD: u8 = 18;
pub const TRENAME: u8 = 20;
pub const RRENAME: u8 = TRENAME + 1;
pub const TREADLINK: u8 = 22;
pub const RREADLINK: u8 = TREADLINK + 1;
pub const TGETATTR: u8 = 24;
pub const RGETATTR: u8 = TGETATTR + 1;
pub const TSETATTR: u8 = 26;
pub const RSETATTR: u8 = TSETATTR + 1;
pub const TXATTRWALK: u8 = 30;
pub const TXATTRCREATE: u8 = 32;
pub const TREADDIR: u8 = 40;
pub const RREADDIR: u8 = TREADDIR + 1;
pub const TFSYNC: u8 = 50;
pub const RFSYNC: u8 = TFSYNC + 1;
pub const TLOCK: u8 = 52;
pub const RLOCK: u8 = TLOCK + 1;
pub const TGETLOCK: u8 = 54;
pub const RGETLOCK: u8 = TGETLOCK + 1;
pub const TLINK: u8 = 70;
pub const RLINK: u8 = TLINK + 1;
pub const TMKDIR: u8 = 72;
pub const RMKDIR: u8 = TMKDIR + 1;
pub const TRENAMEAT: u8 = 74;
pub const RRENAMEAT: u8 = TRENAMEAT + 1;
pub const TUNLINKAT: u8 = 76;
pub const RUNLINKAT: u8 = TUNLINKAT + 1;
pub const TVERSION: u8 = 100;
pub const RVERSION: u8 = TVERSION + 1;
pub const TAUTH: u8 = 102;
pub const TATTACH: u8 = 104;
pub const RATTACH: u8 = TATTACH + 1;
pub const TFLUSH: u8 = 108;
pub const RFLUSH: u8 = TFLUSH + 1;
pub const TWALK: u8 = 110;
pub const RWALK: u8 = TWALK + 1;
pub const TREAD: u8 = 116;
pub const RREAD: u8 = TREAD + 1;
pub const TWRITE: u8 = 118;
pub const RWRITE: u8 = TWRITE + 1;
pub const TCLUNK: u8 = 120;
pub const RCLUNK: u8 = TCLUNK + 1;
pub const TREMOVE: u8 = 122;
pub const RREMOVE: u8 = TREMOVE + 1;

#[must_use]
pub fn mutates(kind: u8) -> bool {
    matches!(
        kind,
        TLCREATE
            | TSYMLINK
            | TMKNOD
            | TRENAME
            | TSETATTR
            | TXATTRCREATE
            | TLINK
            | TMKDIR
            | TRENAMEAT
            | TUNLINKAT
            | TWRITE
    )
}

#[derive(Debug)]
pub struct Reply {
    pub kind: u8,
    pub writer: Writer,
}

impl Reply {
    #[must_use]
    pub fn new(kind: u8) -> Self {
        Self { kind, writer: Writer::new() }
    }

    #[must_use]
    pub fn with(mut self, fill: impl FnOnce(&mut Writer) -> &mut Writer) -> Self {
        fill(&mut self.writer);
        self
    }
}

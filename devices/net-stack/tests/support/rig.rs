use std::rc::Rc;

use device_net_stack::{Config, Stack};

use super::fake::Fake;
use super::frames::{ACK, FIN, GUEST_MAC, REMOTE, SYN, Segment, parse, tcp_fields, tcp_frame};

pub const GUEST_PORT: u16 = 40000;
pub const GUEST_ISN: u32 = 1000;
pub const WINDOW: u16 = 8000;
pub const MSS_AND_SCALE: [u8; 8] = [2, 4, 0x05, 0xb4, 1, 3, 3, 7];

pub fn nothing<T: std::fmt::Debug>(items: &[T]) {
    assert_eq!(items.len(), 0, "unexpected items: {items:?}");
}

pub struct Rig {
    pub stack: Rc<Stack>,
    pub env: Fake,
}

pub fn rig_with(env: Fake, mtu: Option<i32>) -> Rig {
    let config = Config { host_loopback: true, mtu, has_tunnel: false };
    Rig { stack: Rc::new(Stack::new(config, GUEST_MAC)), env }
}

pub fn rig() -> Rig {
    rig_with(Fake::with_udp(), None)
}

impl Rig {
    pub fn send(&mut self, frame: &[u8]) -> Vec<Vec<u8>> {
        assert_eq!(self.stack.send(&mut self.env, frame), Ok(()));
        self.env.take_frames()
    }

    pub fn syn(&mut self, options: &[u8]) -> Vec<Vec<u8>> {
        let segment = Segment {
            source_port: GUEST_PORT,
            destination_port: 443,
            seq: GUEST_ISN,
            ack: 0,
            flags: SYN,
            window: WINDOW,
            options,
            payload: &[],
        };
        self.send(&tcp_frame(REMOTE, &segment))
    }

    pub fn established(&mut self, options: &[u8]) -> Flow {
        nothing(&self.syn(options));
        self.stack.tcp_connected(&mut self.env, 1).unwrap();
        let (seq, _, flags, _) = tcp_fields(&parse(&self.env.take_frames()[0]));
        assert_eq!(flags, SYN | ACK);
        let mut flow = Flow { sent: GUEST_ISN + 1, received: seq + 1 };
        self.guest_segment(&mut flow, ACK, &[], WINDOW);
        flow
    }

    pub fn guest_segment(&mut self, flow: &mut Flow, flags: u8, payload: &[u8], window: u16) -> Vec<Vec<u8>> {
        let segment = Segment {
            source_port: GUEST_PORT,
            destination_port: 443,
            seq: flow.sent,
            ack: flow.received,
            flags,
            window,
            options: &[],
            payload,
        };
        let frames = self.send(&tcp_frame(REMOTE, &segment));
        flow.sent += u32::try_from(payload.len()).unwrap() + u32::from(flags & FIN != 0);
        frames
    }
}

pub struct Flow {
    pub sent: u32,
    pub received: u32,
}

pub fn tcp_of(frames: &[Vec<u8>]) -> Vec<(u32, u32, u8, Vec<u8>)> {
    frames.iter().map(|frame| tcp_fields(&parse(frame))).collect()
}

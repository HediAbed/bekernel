use device_net_stack::{CloseCause, ConnId, FlowId, LookupResult, Token};

#[derive(Debug)]
pub enum NetEvent {
    TcpConnected(ConnId),
    TcpData(ConnId, Vec<u8>),
    TcpRemoteEnd(ConnId),
    TcpDrained(ConnId),
    TcpClosed(ConnId, Option<String>),
    UdpMessage(FlowId, Vec<u8>),
    UdpClosed(FlowId, CloseCause),
    LookupDone(Token, LookupResult),
}

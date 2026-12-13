use std::net::SocketAddr;

use bekernel_server::wisp::frame::{
    CONTROL_STREAM_ID, CloseReason, Destination, Frame, Packet, StreamId, StreamKind,
};
use bytes::Bytes;
use futures_util::{FutureExt, SinkExt, StreamExt};
use tokio::{
    io::AsyncReadExt,
    net::{TcpListener, TcpSocket, TcpStream},
    sync::mpsc,
    task::JoinHandle,
    time::timeout,
};
use tokio_tungstenite::{
    MaybeTlsStream, WebSocketStream, connect_async,
    tungstenite::{Error as WebSocketError, Message, client::IntoClientRequest, http::HeaderValue},
};

use crate::support::{LOOPBACK, TIMEOUT, TestResult, TestServer};

pub type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

pub const WISP_PATH: &str = "/wisp/";
pub const INITIAL_CREDIT: u32 = 128;

pub struct Client {
    pub socket: Socket,
}

impl Client {
    pub async fn connect_with(
        address: SocketAddr,
        path: &str,
        origin: Option<&str>,
    ) -> Result<Self, WebSocketError> {
        let mut request = format!("ws://{address}{path}").into_client_request()?;
        if let Some(origin) = origin {
            request.headers_mut().insert("Origin", HeaderValue::from_str(origin)?);
        }
        let (socket, _) = connect_async(request).await?;
        Ok(Self { socket })
    }

    pub async fn open(server: &TestServer) -> TestResult<Self> {
        let origin = format!("http://{}", server.address);
        let mut client = Self::connect_with(server.address, WISP_PATH, Some(&origin)).await?;
        let greeting = client.next_frame().await?;
        assert_eq!(greeting, Frame::credit(CONTROL_STREAM_ID, INITIAL_CREDIT));
        Ok(client)
    }

    pub async fn send(&mut self, frame: &Frame) -> TestResult {
        self.send_raw(frame.encode()).await
    }

    pub async fn send_raw(&mut self, bytes: Bytes) -> TestResult {
        self.socket.send(Message::Binary(bytes)).await?;
        Ok(())
    }

    pub async fn connect_stream(
        &mut self,
        id: StreamId,
        kind: StreamKind,
        host: &str,
        port: u16,
    ) -> TestResult {
        let destination = Destination { host: host.to_owned(), port };
        self.send(&Frame { stream_id: id, packet: Packet::Connect { kind, destination } }).await
    }

    pub async fn send_data(&mut self, id: StreamId, payload: &[u8]) -> TestResult {
        self.send(&Frame { stream_id: id, packet: Packet::Data(Bytes::copy_from_slice(payload)) }).await
    }

    pub async fn next_frame(&mut self) -> TestResult<Frame> {
        loop {
            let message = timeout(TIMEOUT, self.socket.next()).await?.ok_or("socket ended")??;
            if let Message::Binary(bytes) = message {
                return Ok(Frame::decode(bytes)?);
            }
        }
    }

    pub fn ready_frame(&mut self) -> TestResult<Option<Frame>> {
        match self.socket.next().now_or_never() {
            Some(Some(Ok(Message::Binary(bytes)))) => Ok(Some(Frame::decode(bytes)?)),
            _ => Ok(None),
        }
    }

    pub async fn next_close(&mut self) -> TestResult<(StreamId, CloseReason)> {
        loop {
            let frame = self.next_frame().await?;
            if let Packet::Close(reason) = frame.packet {
                return Ok((frame.stream_id, reason));
            }
        }
    }

    pub async fn expect_close(&mut self, id: StreamId, reason: CloseReason) -> TestResult {
        let frame = self.next_frame().await?;
        assert_eq!(frame, Frame::close(id, reason));
        Ok(())
    }

    pub async fn collect_echo(
        &mut self,
        id: StreamId,
        expected_len: usize,
    ) -> TestResult<Vec<(StreamId, u32)>> {
        let mut echoed = 0;
        let mut credits = Vec::new();
        while echoed < expected_len || credits.is_empty() {
            let frame = self.next_frame().await?;
            match frame.packet {
                Packet::Data(payload) if frame.stream_id == id => echoed += payload.len(),
                Packet::Continue { buffer_remaining } => credits.push((frame.stream_id, buffer_remaining)),
                other => {
                    return Err(format!("unexpected frame {other:?} on stream {}", frame.stream_id).into());
                }
            }
        }
        assert_eq!(echoed, expected_len);
        Ok(credits)
    }

    pub fn ready_close_code(&mut self) -> Option<u16> {
        match self.socket.next().now_or_never() {
            Some(Some(Ok(Message::Close(Some(frame))))) => Some(u16::from(frame.code)),
            _ => None,
        }
    }

    pub async fn next_websocket_close_code(&mut self) -> TestResult<u16> {
        loop {
            let message =
                timeout(TIMEOUT, self.socket.next()).await?.ok_or("socket ended without close frame")??;
            if let Message::Close(Some(frame)) = message {
                return Ok(u16::from(frame.code));
            }
        }
    }
}

pub async fn echo_listener() -> TestResult<(SocketAddr, JoinHandle<()>)> {
    let listener = TcpListener::bind((LOOPBACK, 0)).await?;
    let address = listener.local_addr()?;
    let task = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let (mut reader, mut writer) = socket.split();
                tokio::io::copy(&mut reader, &mut writer).await.ok();
            });
        }
    });
    Ok((address, task))
}

pub fn observed_listener(
    receive_buffer: Option<u32>,
) -> TestResult<(SocketAddr, mpsc::UnboundedReceiver<TcpStream>)> {
    let socket = TcpSocket::new_v4()?;
    if let Some(size) = receive_buffer {
        socket.set_recv_buffer_size(size)?;
    }
    socket.bind(SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, 0)))?;
    let listener = socket.listen(1024)?;
    let address = listener.local_addr()?;
    let (accepted, sockets) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((socket, _)) = listener.accept().await {
            if accepted.send(socket).is_err() {
                break;
            }
        }
    });
    Ok((address, sockets))
}

pub async fn next_accepted(sockets: &mut mpsc::UnboundedReceiver<TcpStream>) -> TestResult<TcpStream> {
    Ok(timeout(TIMEOUT, sockets.recv()).await?.ok_or("listener stopped")?)
}

pub async fn assert_peer_dropped(mut socket: TcpStream) -> TestResult {
    let mut buffer = [0u8; 16];
    let outcome = timeout(TIMEOUT, socket.read(&mut buffer)).await?;
    assert!(matches!(outcome, Ok(0) | Err(_)), "peer socket still open: {outcome:?}");
    Ok(())
}

pub fn upgrade_status(result: Result<Client, WebSocketError>) -> Option<u16> {
    match result {
        Err(WebSocketError::Http(response)) => Some(response.status().as_u16()),
        _ => None,
    }
}

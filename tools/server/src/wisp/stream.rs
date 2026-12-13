use std::{io, ops::ControlFlow, sync::Arc};

use bytes::Bytes;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{
        TcpStream, UdpSocket,
        tcp::{OwnedReadHalf, OwnedWriteHalf},
    },
    sync::{OwnedSemaphorePermit, mpsc},
};

use super::{
    Wisp,
    activity::Activity,
    connect,
    flow::CreditWindow,
    frame::{self, CloseReason, Destination, Frame, StreamId},
    resolver::Resolver,
};

const TCP_READ_CHUNK_BYTES: usize = 16 * 1024;
const UDP_MAX_DATAGRAM_BYTES: usize = 65_535;

type Relay = ControlFlow<CloseReason>;

#[derive(Debug)]
pub struct Queued {
    payload: Bytes,
    _budget: OwnedSemaphorePermit,
}

impl Queued {
    #[must_use]
    pub const fn new(payload: Bytes, budget: OwnedSemaphorePermit) -> Self {
        Self { payload, _budget: budget }
    }
}

#[derive(Debug)]
pub struct StreamContext {
    pub id: StreamId,
    pub wisp: Arc<Wisp>,
    pub resolver: Resolver,
    pub outbound: mpsc::Sender<Bytes>,
}

impl StreamContext {
    async fn emit(&self, frame: Bytes) -> Relay {
        match self.outbound.send(frame).await {
            Ok(()) => ControlFlow::Continue(()),
            Err(_) => ControlFlow::Break(CloseReason::Unknown),
        }
    }

    async fn close(&self, reason: CloseReason) {
        self.outbound.send(Frame::close(self.id, reason).encode()).await.ok();
    }
}

pub async fn run_tcp(context: StreamContext, destination: Destination, inbound: mpsc::Receiver<Queued>) {
    let reason = match connect::connect_tcp(&context.wisp.policy, &context.resolver, &destination).await {
        Ok(socket) => relay_tcp(&context, socket, inbound).await,
        Err(error) => error.close_reason(),
    };
    context.close(reason).await;
}

pub async fn run_udp(context: StreamContext, destination: Destination, inbound: mpsc::Receiver<Queued>) {
    let reason = match connect::connect_udp(&context.wisp.policy, &context.resolver, &destination).await {
        Ok(socket) => relay_udp(&context, &socket, inbound).await,
        Err(error) => error.close_reason(),
    };
    context.close(reason).await;
}

async fn relay_tcp(
    context: &StreamContext,
    socket: TcpStream,
    inbound: mpsc::Receiver<Queued>,
) -> CloseReason {
    let (reader, writer) = socket.into_split();
    let activity = Activity::new();
    tokio::select! {
        reason = upload(context, &activity, writer, inbound) => reason,
        reason = download(context, &activity, reader) => reason,
        () = activity.idle_for(context.wisp.limits.relay_idle_timeout) => CloseReason::NetworkError,
    }
}

async fn upload(
    context: &StreamContext,
    activity: &Activity,
    mut writer: OwnedWriteHalf,
    mut inbound: mpsc::Receiver<Queued>,
) -> CloseReason {
    let mut window = CreditWindow::default();
    while let Some(queued) = inbound.recv().await {
        if writer.write_all(&queued.payload).await.is_err() {
            return CloseReason::NetworkError;
        }
        activity.touch();
        drop(queued);
        if let Some(credit) = window.record_write(inbound.len())
            && let ControlFlow::Break(reason) = context.emit(Frame::credit(context.id, credit).encode()).await
        {
            return reason;
        }
    }
    CloseReason::Voluntary
}

async fn download(context: &StreamContext, activity: &Activity, mut reader: OwnedReadHalf) -> CloseReason {
    loop {
        if let ControlFlow::Break(reason) = download_chunk(context, activity, &mut reader).await {
            return reason;
        }
    }
}

async fn download_chunk(context: &StreamContext, activity: &Activity, reader: &mut OwnedReadHalf) -> Relay {
    let mut frame = frame::data_buffer(context.id, TCP_READ_CHUNK_BYTES);
    match reader.read_buf(&mut frame).await {
        Ok(0) => ControlFlow::Break(CloseReason::Voluntary),
        Ok(_) => {
            activity.touch();
            context.emit(frame.freeze()).await
        }
        Err(_) => ControlFlow::Break(CloseReason::NetworkError),
    }
}

async fn relay_udp(
    context: &StreamContext,
    socket: &UdpSocket,
    mut inbound: mpsc::Receiver<Queued>,
) -> CloseReason {
    let activity = Activity::new();
    let mut datagram = vec![0; UDP_MAX_DATAGRAM_BYTES];
    loop {
        let step = tokio::select! {
            outgoing = inbound.recv() => send_datagram(socket, &activity, outgoing).await,
            received = socket.recv(&mut datagram) => deliver_datagram(context, &activity, &datagram, received).await,
            () = activity.idle_for(context.wisp.limits.relay_idle_timeout) => ControlFlow::Break(CloseReason::NetworkError),
        };
        if let ControlFlow::Break(reason) = step {
            return reason;
        }
    }
}

async fn send_datagram(socket: &UdpSocket, activity: &Activity, outgoing: Option<Queued>) -> Relay {
    let Some(queued) = outgoing else {
        return ControlFlow::Break(CloseReason::Voluntary);
    };
    match socket.send(&queued.payload).await {
        Ok(_) => {
            activity.touch();
            ControlFlow::Continue(())
        }
        Err(_) => ControlFlow::Break(CloseReason::NetworkError),
    }
}

async fn deliver_datagram(
    context: &StreamContext,
    activity: &Activity,
    buffer: &[u8],
    received: io::Result<usize>,
) -> Relay {
    match received {
        Ok(len) => {
            activity.touch();
            context.emit(frame::encode_data(context.id, &buffer[..len])).await
        }
        Err(_) => ControlFlow::Break(CloseReason::NetworkError),
    }
}

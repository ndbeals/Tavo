//! The client side: a jsonrpsee [`Client`] over the line-framed local socket.

use super::line_codec;
use crate::{Instance, endpoint_name};
use futures_lite::StreamExt;
use interprocess::ConnectWaitMode;
use jsonrpsee::core::client::{
    ClientBuilder, ReceivedMessage, TransportReceiverT, TransportSenderT,
};
use std::io;
use std::time::Duration;
use tokio::io::{AsyncWriteExt, ReadHalf, WriteHalf};
use tokio_util::codec::{FramedRead, LinesCodec, LinesCodecError};

/// A connected JSON-RPC client. Typed calls come from
/// [`TavoApiClient`](crate::TavoApiClient).
pub type Client = jsonrpsee::core::client::Client;

/// Why [`connect`] failed.
#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    /// No daemon is listening on the instance's endpoint.
    #[error("no daemon is running for this instance")]
    NotRunning,
    /// The endpoint exists but refuses us: another user (or another security context) owns it.
    #[error(
        "the daemon's pipe refused access: it was created by another user or security context; \
         if it is your own daemon, `tavo daemon stop --force` ends it"
    )]
    AccessDenied,
    /// The endpoint exists but did not accept a connection within [`CONNECT_TIMEOUT`].
    #[error(
        "the daemon is not accepting connections; if this persists, \
         `tavo daemon stop --force` ends it"
    )]
    Busy,
    /// Connecting failed for another reason.
    #[error("connecting to the daemon failed: {0}")]
    Io(#[from] io::Error),
}

/// Why sending or receiving on the connection failed.
#[derive(Debug, thiserror::Error)]
pub enum LineError {
    /// The underlying stream failed.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// A line was unreadable (e.g. longer than the limit).
    #[error(transparent)]
    Codec(#[from] LinesCodecError),
    /// The daemon closed the connection.
    #[error("the daemon closed the connection")]
    Closed,
}

/// Writes each message as one line.
struct LineSender(WriteHalf<Stream>);

impl TransportSenderT for LineSender {
    type Error = LineError;

    async fn send(&mut self, mut msg: String) -> Result<(), LineError> {
        msg.push('\n');
        self.0.write_all(msg.as_bytes()).await?;
        self.0.flush().await?;
        Ok(())
    }

    async fn close(&mut self) -> Result<(), LineError> {
        self.0.shutdown().await?;
        Ok(())
    }
}

/// Reads one message per line.
struct LineReceiver(FramedRead<ReadHalf<Stream>, LinesCodec>);

impl TransportReceiverT for LineReceiver {
    type Error = LineError;

    async fn receive(&mut self) -> Result<ReceivedMessage, LineError> {
        match self.0.next().await {
            Some(line) => Ok(ReceivedMessage::Text(line?)),
            None => Err(LineError::Closed),
        }
    }
}

/// Connects to the daemon serving `instance`. Must be called inside a tokio runtime.
///
/// Waits at most [`CONNECT_TIMEOUT`] for the daemon to accept (a busy pipe otherwise waits
/// forever).
pub async fn connect(instance: &Instance) -> Result<Client, ConnectError> {
    connect_within(instance, CONNECT_TIMEOUT).await
}

/// How long [`connect`] waits for a daemon whose pipe exists but has no free instance.
pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

/// The client end of the pipe. interprocess's local-socket `connect` ignores the wait mode on
/// Windows (it always waits forever for a busy pipe), so the named-pipe type is used directly.
#[cfg(windows)]
type Stream = interprocess::os::windows::named_pipe::tokio::DuplexPipeStream<
    interprocess::os::windows::named_pipe::pipe_mode::Bytes,
>;

#[cfg(windows)]
async fn open_stream(instance: &Instance, timeout: Duration) -> io::Result<Stream> {
    let path = format!(r"\\.\pipe\{}", endpoint_name(instance)?);
    Stream::connect_by_path_with_wait_mode(path, ConnectWaitMode::Timeout(timeout)).await
}

async fn connect_within(instance: &Instance, timeout: Duration) -> Result<Client, ConnectError> {
    let stream = open_stream(instance, timeout)
        .await
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => ConnectError::NotRunning,
            io::ErrorKind::PermissionDenied => ConnectError::AccessDenied,
            io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => ConnectError::Busy,
            _ => ConnectError::Io(error),
        })?;
    let (reader, writer) = tokio::io::split(stream);
    Ok(ClientBuilder::default().build_with_tokio(
        LineSender(writer),
        LineReceiver(FramedRead::new(reader, line_codec())),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{StubServer, serve_for_test, unique_instance};
    use crate::{TavoApiClient, TavoApiServer, Topic};
    use jsonrpsee::RpcModule;
    use std::sync::atomic::Ordering;
    use std::time::Duration;
    use tokio_util::sync::CancellationToken;

    /// Serves a stub; the returned stub shares its `subscription_closed` flag with the served one.
    fn serve_stub() -> (Instance, StubServer, CancellationToken) {
        let stub = StubServer::default();
        let served = StubServer {
            subscription_closed: stub.subscription_closed.clone(),
        };
        let mut module = RpcModule::new(());
        module.merge(served.into_rpc()).unwrap();
        let (instance, shutdown) = serve_for_test(module);
        (instance, stub, shutdown)
    }

    #[tokio::test]
    async fn typed_calls_over_pipe() {
        let (instance, _stub, _shutdown) = serve_stub();
        let client = connect(&instance).await.unwrap();
        assert_eq!(client.daemon_info().await.unwrap(), StubServer::info());
    }

    #[tokio::test]
    async fn typed_subscription_over_pipe() {
        let (instance, stub, _shutdown) = serve_stub();
        let client = connect(&instance).await.unwrap();
        let mut sub = client.subscribe_events(vec![Topic::Devices]).await.unwrap();
        for n in 1..=2u8 {
            let event = tokio::time::timeout(Duration::from_secs(2), sub.next())
                .await
                .expect("no event within 2 s")
                .expect("subscription ended")
                .unwrap();
            assert_eq!(event, StubServer::removed(n));
        }
        drop(sub);
        tokio::time::timeout(Duration::from_secs(1), async {
            while !stub.subscription_closed.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("server did not see the subscription close within 1 s");
    }

    #[tokio::test]
    async fn typed_buttons_event_over_pipe() {
        let (instance, _stub, _shutdown) = serve_stub();
        let client = connect(&instance).await.unwrap();
        let mut sub = client.subscribe_events(vec![Topic::Buttons]).await.unwrap();
        let mut events = Vec::new();
        for _ in 0..3 {
            let event = tokio::time::timeout(Duration::from_secs(2), sub.next())
                .await
                .expect("no event within 2 s")
                .expect("subscription ended")
                .unwrap();
            events.push(event);
        }
        assert_eq!(events[2], StubServer::buttons_event());
        assert_eq!(events[2].topic(), Topic::Buttons);
    }

    #[tokio::test]
    async fn connect_without_daemon_is_not_running() {
        assert!(matches!(
            connect(&unique_instance()).await,
            Err(ConnectError::NotRunning)
        ));
    }

    /// A pipe that exists but never frees an instance (a wedged daemon) times out instead of
    /// hanging the client.
    #[tokio::test]
    async fn connect_to_a_busy_pipe_times_out() {
        let instance = unique_instance();
        // Bound but never accepting: its single pipe instance goes to the first client.
        let _listener = crate::transport::bind(&instance).unwrap();
        let _first = connect(&instance).await.unwrap();
        let started = std::time::Instant::now();
        let second = tokio::time::timeout(
            Duration::from_secs(5),
            connect_within(&instance, Duration::from_millis(300)),
        )
        .await
        .expect("connect did not give up");
        assert!(matches!(second, Err(ConnectError::Busy)), "{second:?}");
        assert!(started.elapsed() < Duration::from_secs(3));
    }
}

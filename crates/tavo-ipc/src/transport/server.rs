//! Serving a jsonrpsee [`RpcModule`] over line-framed local-socket connections.

use super::line_codec;
use futures_lite::StreamExt;
use interprocess::local_socket::tokio::{Listener, Stream};
use interprocess::local_socket::traits::tokio::Listener as _;
use jsonrpsee::types::{
    ErrorCode, ErrorObject, Id, InvalidRequest, Notification, Response, ResponsePayload,
};
use jsonrpsee::{ConnectionId, RpcModule};
use serde_json::value::RawValue;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::task::JoinSet;
use tokio_util::codec::FramedRead;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;

/// Per-connection queue depth for outgoing lines, and per-call buffer for subscription
/// notifications.
pub const SUBSCRIPTION_BUFFER: usize = 256;

/// Pause after a failed accept, so a persistent error doesn't spin.
const ACCEPT_RETRY: Duration = Duration::from_millis(100);

/// At shutdown, how long subscriptions' final notifications may take to reach the writer.
const SHUTDOWN_GRACE: Duration = Duration::from_millis(250);

/// Notifications of one call; ends at once for anything but a subscription.
type Notifications = mpsc::Receiver<Box<RawValue>>;

/// Who sent a call. [`serve`] puts one in every call's extensions; a method declared
/// `with_extensions` reads it with `ext.get::<Peer>()`.
#[derive(Debug, Clone)]
pub struct Peer {
    /// Unique among this server's connections.
    pub id: ConnectionId,
    /// Cancelled once the connection has closed.
    pub closed: CancellationToken,
}

/// Accepts connections and answers each line through `module` until `shutdown` fires, then
/// returns once every connection task has ended: each gets [`SHUTDOWN_GRACE`] to pass on its
/// subscriptions' final notifications and again to write out what is queued. Callers should
/// still bound the wait.
///
/// Callers with an `RpcModule<T>` (e.g. from `into_rpc()`) merge it into `RpcModule::new(())`.
pub async fn serve(listener: Listener, module: RpcModule<()>, shutdown: CancellationToken) {
    let module = Arc::new(module);
    let connections = TaskTracker::new();
    let mut next_id = 0;
    loop {
        let accepted = tokio::select! {
            () = shutdown.cancelled() => break,
            accepted = listener.accept() => accepted,
        };
        match accepted {
            Ok(stream) => {
                next_id += 1;
                let id = ConnectionId(next_id);
                connections.spawn(connection(stream, module.clone(), shutdown.clone(), id));
            }
            Err(error) => {
                tracing::warn!(%error, "accepting an IPC connection failed");
                tokio::select! {
                    () = shutdown.cancelled() => break,
                    () = tokio::time::sleep(ACCEPT_RETRY) => {}
                }
            }
        }
    }
    drop(listener);
    connections.close();
    connections.wait().await;
}

/// One client: answers its lines in order; subscription notifications are forwarded by
/// per-call tasks into the same writer.
async fn connection(
    stream: Stream,
    module: Arc<RpcModule<()>>,
    shutdown: CancellationToken,
    id: ConnectionId,
) {
    let peer = Peer {
        id,
        closed: CancellationToken::new(),
    };
    let _closed = peer.closed.clone().drop_guard();
    // A clone shares the methods; only the extensions are this connection's own.
    let mut module = RpcModule::clone(&module);
    module.extensions_mut().insert(peer);
    let (reader, writer) = tokio::io::split(stream);
    let mut lines = FramedRead::new(reader, line_codec());
    let (out, out_rx) = mpsc::channel(SUBSCRIPTION_BUFFER);
    let writer = tokio::spawn(write_lines(writer, out_rx));
    let mut forwarders = JoinSet::new();

    loop {
        // A line is answered completely (response queued) before shutdown is checked again.
        let next = tokio::select! {
            () = shutdown.cancelled() => {
                // Subscriptions end with a "shutting down" error notification on the same
                // token; give the forwarders a moment to pass those on before aborting them.
                let drain = async { while forwarders.join_next().await.is_some() {} };
                let _ = tokio::time::timeout(SHUTDOWN_GRACE, drain).await;
                break;
            }
            next = lines.next() => next,
        };
        let line = match next {
            None => break,
            Some(Ok(line)) => line,
            Some(Err(error)) => {
                tracing::debug!(%error, "closing IPC connection after an unreadable line");
                break;
            }
        };
        let (response, notifications) = handle_line(&module, &line).await;
        if let Some(response) = response
            && out.send(response).await.is_err()
        {
            break; // the writer has failed: the client is gone
        }
        for rx in notifications {
            if !(rx.is_closed() && rx.is_empty()) {
                forwarders.spawn(forward(rx, out.clone()));
            }
        }
        while forwarders.try_join_next().is_some() {}
    }

    // Aborting the forwarders drops their receivers, so server-side subscriptions see closed
    // sinks. Then the writer drains what's queued and ends once every sender is gone; at
    // shutdown only briefly, since a client that isn't reading would hold it forever.
    forwarders.shutdown().await;
    drop(out);
    if shutdown.is_cancelled() {
        let mut writer = writer;
        if tokio::time::timeout(SHUTDOWN_GRACE, &mut writer)
            .await
            .is_err()
        {
            writer.abort();
        }
    } else {
        let _ = writer.await;
    }
}

async fn write_lines(mut writer: impl AsyncWrite + Unpin, mut lines: mpsc::Receiver<String>) {
    while let Some(mut line) = lines.recv().await {
        line.push('\n');
        if let Err(error) = writer.write_all(line.as_bytes()).await {
            tracing::debug!(%error, "IPC write failed; closing the connection");
            return;
        }
    }
}

async fn forward(mut notifications: Notifications, out: mpsc::Sender<String>) {
    while let Some(notification) = notifications.recv().await {
        if out.send(notification.get().to_owned()).await.is_err() {
            return;
        }
    }
}

/// Answers one line: a single message or a batch. Returns the response text (`None` when
/// nothing is owed, e.g. for notifications) and each call's notification receiver.
async fn handle_line(module: &RpcModule<()>, line: &str) -> (Option<String>, Vec<Notifications>) {
    if !line.trim_start().starts_with('[') {
        let (response, notifications) = call(module, line).await;
        return (response, notifications.into_iter().collect());
    }
    let Ok(batch) = serde_json::from_str::<Vec<&RawValue>>(line) else {
        return (
            Some(error_response(Id::Null, ErrorCode::ParseError)),
            Vec::new(),
        );
    };
    if batch.is_empty() {
        return (
            Some(error_response(Id::Null, ErrorCode::InvalidRequest)),
            Vec::new(),
        );
    }
    let mut responses = Vec::new();
    let mut subscriptions = Vec::new();
    for item in batch {
        let (response, notifications) = call(module, item.get()).await;
        responses.extend(response);
        subscriptions.extend(notifications);
    }
    let response = (!responses.is_empty()).then(|| format!("[{}]", responses.join(",")));
    (response, subscriptions)
}

/// One message through the module. `raw_json_request` only accepts well-formed requests, so
/// notifications (no `id`) are dropped here and everything else gets the error jsonrpsee's own
/// server would send.
async fn call(module: &RpcModule<()>, message: &str) -> (Option<String>, Option<Notifications>) {
    match module.raw_json_request(message, SUBSCRIPTION_BUFFER).await {
        Ok((response, notifications)) => (Some(response.get().to_owned()), Some(notifications)),
        Err(_) if is_notification(message) => {
            tracing::debug!("ignoring a JSON-RPC notification from a client");
            (None, None)
        }
        Err(_) => (Some(rejection(message)), None),
    }
}

/// A well-formed notification: no `id` member at all. A request whose `id` is merely invalid
/// (`{}`, `1.5`) is not one; it is owed an error.
fn is_notification(message: &str) -> bool {
    serde_json::from_str::<Notification<Option<&RawValue>>>(message).is_ok()
        && serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(message)
            .is_ok_and(|object| !object.contains_key("id"))
}

/// Invalid request (keeping the `id` if one can be read) for valid JSON; parse error otherwise.
fn rejection(message: &str) -> String {
    let (id, code) = match serde_json::from_str::<InvalidRequest>(message) {
        Ok(request) => (request.id, ErrorCode::InvalidRequest),
        Err(_) if serde_json::from_str::<serde::de::IgnoredAny>(message).is_ok() => {
            (Id::Null, ErrorCode::InvalidRequest)
        }
        Err(_) => (Id::Null, ErrorCode::ParseError),
    };
    error_response(id, code)
}

fn error_response(id: Id<'_>, code: ErrorCode) -> String {
    let response = Response::<()>::new(ResponsePayload::error(ErrorObject::from(code)), id);
    serde_json::to_string(&response).expect("a JSON-RPC error response serializes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_util::{LineClient, serve_for_test, unique_instance};
    use crate::transport::{MAX_MESSAGE_BYTES, bind};
    use serde_json::{Value, json};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    const PING: &str = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;

    /// `ping` → `"pong"`, and a `tick` subscription (notifications `tock`, unsubscribe `untick`)
    /// sending 1, 2, 3… every 20 ms; the flag is set once its sink reports closed.
    fn test_module() -> (RpcModule<()>, Arc<AtomicBool>) {
        let closed = Arc::new(AtomicBool::new(false));
        let mut module = RpcModule::new(());
        module.register_method("ping", |_, _, _| "pong").unwrap();
        let flag = closed.clone();
        module
            .register_subscription("tick", "tock", "untick", move |_, pending, _, _| {
                let flag = flag.clone();
                async move {
                    let sink = pending.accept().await?;
                    let mut n = 0u64;
                    loop {
                        tokio::select! {
                            _ = sink.closed() => break,
                            _ = tokio::time::sleep(Duration::from_millis(20)) => {
                                n += 1;
                                let msg = jsonrpsee::core::to_json_raw_value(&n)?;
                                if sink.send(msg).await.is_err() {
                                    break;
                                }
                            }
                        }
                    }
                    flag.store(true, Ordering::SeqCst);
                    Ok(())
                }
            })
            .unwrap();
        (module, closed)
    }

    async fn wait_for(flag: &AtomicBool) {
        tokio::time::timeout(Duration::from_secs(1), async {
            while !flag.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("flag not set within 1 s");
    }

    async fn assert_ping(client: &mut LineClient) {
        assert_eq!(
            client.request(PING).await,
            json!({"jsonrpc":"2.0","id":1,"result":"pong"})
        );
    }

    #[tokio::test]
    async fn request_response_over_pipe() {
        let (module, _) = test_module();
        let (instance, _shutdown) = serve_for_test(module);
        let mut client = LineClient::connect(&instance).await;
        assert_eq!(
            client.request_raw(PING).await,
            r#"{"jsonrpc":"2.0","id":1,"result":"pong"}"#
        );
    }

    #[tokio::test]
    async fn subscription_notifications_arrive_and_unsubscribe_ends_them() {
        let (module, closed) = test_module();
        let (instance, _shutdown) = serve_for_test(module);
        let mut client = LineClient::connect(&instance).await;

        let sub = client
            .request(r#"{"jsonrpc":"2.0","id":7,"method":"tick"}"#)
            .await;
        assert_eq!(sub["id"], 7);
        let sub_id = sub["result"].clone();
        assert!(sub_id.is_number() || sub_id.is_string(), "{sub}");
        for expected in 1..=2u64 {
            let note = client.recv_json().await;
            assert_eq!(note["method"], "tock");
            assert_eq!(note["params"]["subscription"], sub_id);
            assert_eq!(note["params"]["result"], expected);
        }

        let unsub = json!({"jsonrpc":"2.0","id":8,"method":"untick","params":[sub_id]}).to_string();
        client.send(&unsub).await;
        // Notifications already queued may arrive before the unsubscribe response.
        let resp = loop {
            let line = client.recv_json().await;
            if line.get("id").is_some() {
                break line;
            }
        };
        assert_eq!(resp, json!({"jsonrpc":"2.0","id":8,"result":true}));
        wait_for(&closed).await;
    }

    #[tokio::test]
    async fn dropped_client_ends_its_subscription() {
        let (module, closed) = test_module();
        let (instance, _shutdown) = serve_for_test(module);
        let mut client = LineClient::connect(&instance).await;
        client
            .request(r#"{"jsonrpc":"2.0","id":1,"method":"tick"}"#)
            .await;
        assert_eq!(client.recv_json().await["method"], "tock");
        drop(client);
        wait_for(&closed).await;

        let mut other = LineClient::connect(&instance).await;
        assert_ping(&mut other).await;
    }

    #[tokio::test]
    async fn garbage_line_gets_parse_error_and_connection_survives() {
        let (module, _) = test_module();
        let (instance, _shutdown) = serve_for_test(module);
        let mut client = LineClient::connect(&instance).await;

        let resp = client.request("not json").await;
        assert_eq!(resp["error"]["code"], -32700, "{resp}");
        assert_eq!(resp["id"], Value::Null);
        assert_ping(&mut client).await;

        let resp = client.request("[1,2]").await;
        let text = resp.to_string();
        assert!(text.contains("\"error\""), "{text}");
        assert_ping(&mut client).await;

        let mut half = LineClient::connect(&instance).await;
        half.send_partial(r#"{"jsonrpc":"2.0","id":1,"me"#).await;
        drop(half);

        let mut third = LineClient::connect(&instance).await;
        assert_ping(&mut third).await;
    }

    #[tokio::test]
    async fn batches_and_notifications() {
        let (module, _) = test_module();
        let (instance, _shutdown) = serve_for_test(module);
        let mut client = LineClient::connect(&instance).await;

        let resp = client
            .request(r#"[{"jsonrpc":"2.0","id":1,"method":"ping"},{"id":2},3]"#)
            .await;
        let invalid = |id: Value| json!({"jsonrpc":"2.0","id":id,"error":{"code":-32600,"message":"Invalid request"}});
        assert_eq!(
            resp,
            json!([{"jsonrpc":"2.0","id":1,"result":"pong"}, invalid(json!(2)), invalid(Value::Null)])
        );
        assert_eq!(client.request("[]").await["error"]["code"], -32600);
        assert_eq!(client.request("[1,").await["error"]["code"], -32700);

        // Notifications (no id) get no reply; the next line answers the ping.
        client.send(r#"{"jsonrpc":"2.0","method":"ping"}"#).await;
        client.send(r#"[{"jsonrpc":"2.0","method":"ping"}]"#).await;
        assert_ping(&mut client).await;
    }

    /// An `id` that is present but not a valid id is a bad request, not a notification: the
    /// client gets an error instead of waiting forever.
    #[tokio::test]
    async fn invalid_ids_get_an_error_not_silence() {
        let (module, _) = test_module();
        let (instance, _shutdown) = serve_for_test(module);
        let mut client = LineClient::connect(&instance).await;
        for bad in [
            r#"{"jsonrpc":"2.0","id":{},"method":"ping"}"#,
            r#"{"jsonrpc":"2.0","id":1.5,"method":"ping"}"#,
            r#"{"jsonrpc":"2.0","id":[1],"method":"ping"}"#,
        ] {
            let resp = client.request(bad).await;
            assert_eq!(resp["error"]["code"], -32600, "{bad} -> {resp}");
            assert_eq!(resp["id"], Value::Null, "{bad} -> {resp}");
        }
        assert_ping(&mut client).await;
    }

    /// Subscriptions that end themselves with an error on shutdown get that notification to
    /// the client before the connection closes.
    #[tokio::test]
    async fn shutdown_error_notification_reaches_the_client() {
        let shutdown = CancellationToken::new();
        let token = shutdown.clone();
        let mut module = RpcModule::new(());
        module
            .register_subscription("watch", "watched", "unwatch", move |_, pending, _, _| {
                let token = token.clone();
                async move {
                    let _sink = pending.accept().await?;
                    token.cancelled().await;
                    let error = jsonrpsee::types::ErrorObjectOwned::owned(
                        -32001,
                        "daemon is shutting down",
                        None::<()>,
                    );
                    Err(jsonrpsee::core::SubscriptionError::from_json(
                        serde_json::value::to_raw_value(&error)?,
                    ))
                }
            })
            .unwrap();
        let instance = unique_instance();
        let listener = bind(&instance).unwrap();
        let server = tokio::spawn(serve(listener, module, shutdown.clone()));
        let mut client = LineClient::connect(&instance).await;
        let sub = client
            .request(r#"{"jsonrpc":"2.0","id":1,"method":"watch"}"#)
            .await;
        assert!(sub["result"].is_u64(), "{sub}");

        shutdown.cancel();
        let note = client.recv_json().await;
        assert_eq!(note["method"], "watched", "{note}");
        assert_eq!(note["params"]["error"]["code"], -32001, "{note}");
        assert!(
            client.recv_eof().await,
            "connection should close after the notification"
        );
        tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .expect("serve did not return within 2 s")
            .unwrap();
    }

    #[tokio::test]
    async fn oversized_line_closes_only_that_connection() {
        let (module, _) = test_module();
        let (instance, _shutdown) = serve_for_test(module);
        let mut big = LineClient::connect(&instance).await;
        let mut line = "x".repeat(MAX_MESSAGE_BYTES + 1);
        line.push('\n');
        // The server may close mid-write; a write error is fine.
        big.try_send_partial(&line).await;
        assert!(big.recv_eof().await, "connection should be closed");

        let mut other = LineClient::connect(&instance).await;
        assert_ping(&mut other).await;
    }

    #[tokio::test]
    async fn serve_returns_after_shutdown() {
        let (module, _) = test_module();
        let instance = unique_instance();
        let listener = bind(&instance).unwrap();
        let shutdown = CancellationToken::new();
        let server = tokio::spawn(serve(listener, module, shutdown.clone()));

        let mut client = LineClient::connect(&instance).await;
        assert_ping(&mut client).await;
        client
            .request(r#"{"jsonrpc":"2.0","id":2,"method":"tick"}"#)
            .await;

        shutdown.cancel();
        tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .expect("serve did not return within 2 s")
            .unwrap();
        drop(client);
    }
}

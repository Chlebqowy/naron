//! The bridge connection. Runs on its own thread (a small tokio runtime), so a UI needs no
//! async runtime: [`BridgeClient::send`] queues a message, [`BridgeClient::poll`] drains what
//! arrived, and the `wake` callback (e.g. egui's `request_repaint`) fires on every arrival.
//!
//! Reconnects on its own every few seconds (like the web client), and gets a fresh
//! `bridge:hello` each time. Messages sent while disconnected are reported back as failed.

use crate::event::ServerEvent;
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

/// Where to connect: `ws://host:port` (the `/ws` path is added) and an optional token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    pub base_url: String,
    pub token: Option<String>,
    pub fingerprint: Option<String>,
}

impl Target {
    pub fn new(base_url: impl Into<String>) -> Self {
        Self { base_url: base_url.into(), token: None, fingerprint: None }
    }

    fn ws_url(&self) -> String {
        let base = self.base_url.trim_end_matches('/');
        format!("{base}/ws")
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ConnState {
    Connecting,
    Connected,
    /// Lost or failed; retrying after the delay.
    Disconnected { error: String },
}

// Events are moved through a channel once each; boxing the big variant buys nothing.
#[allow(clippy::large_enum_variant)]
#[derive(Debug, Clone, PartialEq)]
pub enum ClientEvent {
    State(ConnState),
    /// A server message. `req_id` is set on direct replies to a request (and on the
    /// `bridge:error` that fails it).
    Event { event: ServerEvent, req_id: Option<u64> },
    /// A request couldn't be sent (not connected).
    SendFailed { req_id: u64 },
}

/// Connection settings (defaults match the web client).
#[derive(Debug, Clone)]
pub struct Options {
    pub reconnect_delay: Duration,
    pub ping_interval: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self { reconnect_delay: Duration::from_millis(4500), ping_interval: Duration::from_secs(15) }
    }
}

type Wake = Arc<dyn Fn() + Send + Sync>;
type EventObserver = Arc<dyn Fn(&ServerEvent) + Send + Sync>;

pub struct BridgeClient {
    out: mpsc::UnboundedSender<(u64, Value)>,
    events: std::sync::mpsc::Receiver<ClientEvent>,
    next_id: AtomicU64,
    target: Target,
    connected: Arc<AtomicBool>,
}

/// Sends on a client's connection from elsewhere, without waiting for the reply (answering a
/// notification while the UI sleeps).
#[derive(Clone)]
pub struct Link {
    out: mpsc::UnboundedSender<(u64, Value)>,
    connected: Arc<AtomicBool>,
}

impl Link {
    /// False if the client isn't connected.
    pub fn send(&self, msg: Value) -> bool {
        self.connected.load(Ordering::Relaxed) && self.out.send((0, msg)).is_ok()
    }
}

impl BridgeClient {
    /// Starts connecting in the background. Dropping the client closes the connection.
    pub fn connect(target: Target, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self::connect_with(target, Options::default(), wake)
    }

    pub fn connect_with(target: Target, opts: Options, wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self::connect_observed(target, opts, wake, None)
    }

    /// Like [`Self::connect`], plus a callback invoked on the background bridge thread as each
    /// [`ServerEvent`] arrives (runs even when the Android UI loop is paused in the background).
    pub fn connect_with_observer(
        target: Target,
        wake: impl Fn() + Send + Sync + 'static,
        observer: impl Fn(&ServerEvent) + Send + Sync + 'static,
    ) -> Self {
        Self::connect_observed(target, Options::default(), wake, Some(Arc::new(observer)))
    }

    fn connect_observed(
        target: Target,
        opts: Options,
        wake: impl Fn() + Send + Sync + 'static,
        observer: Option<EventObserver>,
    ) -> Self {
        let (out_tx, out_rx) = mpsc::unbounded_channel();
        let (ev_tx, ev_rx) = std::sync::mpsc::channel();
        let wake: Wake = Arc::new(wake);
        let t = target.clone();
        let connected = Arc::new(AtomicBool::new(false));
        let on = connected.clone();
        std::thread::Builder::new()
            .name("naron-bridge".into())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("tokio runtime");
                rt.block_on(run(t, opts, out_rx, ev_tx, wake, observer, &on));
                on.store(false, Ordering::Relaxed);
            })
            .expect("spawn bridge thread");
        Self { out: out_tx, events: ev_rx, next_id: AtomicU64::new(1), target, connected }
    }

    pub fn target(&self) -> &Target {
        &self.target
    }

    pub fn link(&self) -> Link {
        Link { out: self.out.clone(), connected: self.connected.clone() }
    }

    /// Queues a request (built with [`crate::request`]); returns its id for matching replies.
    pub fn send(&self, mut msg: Value) -> u64 {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if let Value::Object(m) = &mut msg {
            m.insert("reqId".into(), Value::String(format!("r-{id}")));
        }
        let _ = self.out.send((id, msg));
        id
    }

    /// Everything that arrived since the last call.
    pub fn poll(&self) -> Vec<ClientEvent> {
        self.events.try_iter().collect()
    }
}

fn req_id_of(v: &Value) -> Option<u64> {
    v.get("reqId")?.as_str()?.strip_prefix("r-")?.parse().ok()
}

async fn run(
    target: Target,
    opts: Options,
    mut out: mpsc::UnboundedReceiver<(u64, Value)>,
    events: std::sync::mpsc::Sender<ClientEvent>,
    wake: Wake,
    observer: Option<EventObserver>,
    connected: &AtomicBool,
) {
    let emit = |e: ClientEvent| -> bool {
        if let ClientEvent::State(state) = &e {
            connected.store(matches!(state, ConnState::Connected), Ordering::Relaxed);
        }
        let ok = events.send(e).is_ok();
        wake();
        ok
    };
    loop {
        if !emit(ClientEvent::State(ConnState::Connecting)) {
            return; // client dropped
        }
        let error = match connect(&target).await {
            Err(e) => e,
            Ok(ws) => {
                emit(ClientEvent::State(ConnState::Connected));
                let (mut sink, mut stream) = ws.split();
                let mut ping = tokio::time::interval(opts.ping_interval);
                ping.tick().await;
                loop {
                    tokio::select! {
                        msg = stream.next() => match msg {
                            Some(Ok(Message::Text(text))) => {
                                let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
                                if let Some(event) = ServerEvent::parse(&v) {
                                    if let Some(obs) = &observer {
                                        obs(&event);
                                    }
                                    emit(ClientEvent::Event { req_id: req_id_of(&v), event });
                                }
                            }
                            Some(Ok(Message::Close(_))) | None => break "connection closed".to_owned(),
                            Some(Ok(_)) => {}
                            Some(Err(e)) => break e.to_string(),
                        },
                        item = out.recv() => match item {
                            Some((id, msg)) => {
                                if sink.send(Message::Text(msg.to_string().into())).await.is_err() {
                                    emit(ClientEvent::SendFailed { req_id: id });
                                    break "send failed".to_owned();
                                }
                            }
                            None => {
                                let _ = sink.close().await;
                                return; // client dropped
                            }
                        },
                        _ = ping.tick() => {
                            if let Err(e) = sink.send(Message::Ping(Vec::new().into())).await {
                                break e.to_string();
                            }
                        }
                    }
                }
            }
        };
        if !emit(ClientEvent::State(ConnState::Disconnected { error })) {
            return;
        }
        // wait before retrying; requests sent meanwhile fail right away
        let sleep = tokio::time::sleep(opts.reconnect_delay);
        tokio::pin!(sleep);
        loop {
            tokio::select! {
                _ = &mut sleep => break,
                item = out.recv() => match item {
                    Some((id, _)) => { emit(ClientEvent::SendFailed { req_id: id }); }
                    None => return,
                },
            }
        }
    }
}

type Ws = crate::tls::Socket;

async fn connect(target: &Target) -> Result<Ws, String> {
    let mut req = target.ws_url().into_client_request().map_err(|e| e.to_string())?;
    if let Some(t) = target.token.as_deref().filter(|t| !t.is_empty()) {
        let value = format!("Bearer {t}").parse().map_err(|e: tokio_tungstenite::tungstenite::http::header::InvalidHeaderValue| e.to_string())?;
        req.headers_mut().insert("Authorization", value);
    }
    let connecting = crate::tls::connect(req, target.fingerprint.as_deref());
    match tokio::time::timeout(Duration::from_secs(10), connecting).await {
        Ok(result) => result,
        Err(_) => Err("timed out".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::request;
    use serde_json::json;
    use std::time::Instant;
    use tokio::net::TcpListener;

    /// A tiny bridge: sends `bridge:hello`, answers `session:new` with `session:created`
    /// (echoing reqId), closes the connection on `test:drop`.
    async fn fake_bridge(listener: TcpListener) {
        loop {
            let Ok((tcp, _)) = listener.accept().await else { return };
            tokio::spawn(async move {
                let mut ws = tokio_tungstenite::accept_async(tcp).await.unwrap();
                ws.send(Message::Text(json!({"type": "bridge:hello", "version": "1.2.0", "sessions": []}).to_string().into())).await.unwrap();
                while let Some(Ok(Message::Text(t))) = ws.next().await {
                    let v: Value = serde_json::from_str(&t).unwrap();
                    match v["type"].as_str() {
                        Some("session:new") => {
                            let reply = json!({"type": "session:created", "reqId": v["reqId"], "session": {"id": "claude-x", "title": "New"}});
                            ws.send(Message::Text(reply.to_string().into())).await.unwrap();
                        }
                        Some("test:drop") => return,
                        _ => {}
                    }
                }
            });
        }
    }

    fn wait_for(client: &BridgeClient, mut f: impl FnMut(&ClientEvent) -> bool) -> Vec<ClientEvent> {
        let start = Instant::now();
        let mut seen = Vec::new();
        while start.elapsed() < Duration::from_secs(5) {
            for e in client.poll() {
                let hit = f(&e);
                seen.push(e);
                if hit {
                    return seen;
                }
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out; saw {seen:?}");
    }

    #[test]
    fn connects_requests_and_reconnects() {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let listener = rt.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let port = listener.local_addr().unwrap().port();
        rt.spawn(fake_bridge(listener));

        let opts = Options { reconnect_delay: Duration::from_millis(100), ..Default::default() };
        let client = BridgeClient::connect_with(Target::new(format!("ws://127.0.0.1:{port}")), opts, || {});
        wait_for(&client, |e| matches!(e, ClientEvent::Event { event: ServerEvent::Hello(_), .. }));

        let id = client.send(request::new_session(&request::NewSession::default()));
        let seen = wait_for(&client, |e| matches!(e, ClientEvent::Event { event: ServerEvent::SessionCreated(_), .. }));
        let Some(ClientEvent::Event { req_id, event: ServerEvent::SessionCreated(s) }) = seen.last() else { panic!() };
        assert_eq!((*req_id, s.id.as_str()), (Some(id), "claude-x"));

        // the bridge drops us: we see it and come back with a fresh hello
        client.send(json!({"type": "test:drop"}));
        wait_for(&client, |e| matches!(e, ClientEvent::State(ConnState::Disconnected { .. })));
        wait_for(&client, |e| matches!(e, ClientEvent::Event { event: ServerEvent::Hello(_), .. }));
    }

    #[test]
    fn unreachable_bridge_reports_and_fails_sends() {
        let opts = Options { reconnect_delay: Duration::from_secs(5), ..Default::default() };
        let client = BridgeClient::connect_with(Target::new("ws://127.0.0.1:9"), opts, || {});
        wait_for(&client, |e| matches!(e, ClientEvent::State(ConnState::Disconnected { .. })));
        let id = client.send(request::usage_refresh());
        wait_for(&client, |e| *e == ClientEvent::SendFailed { req_id: id });
    }

    #[test]
    fn token_stays_out_of_the_url() {
        let t = Target { base_url: "ws://10.0.0.2:8787/".into(), token: Some("abc".into()), fingerprint: None };
        assert_eq!(t.ws_url(), "ws://10.0.0.2:8787/ws");
    }
}

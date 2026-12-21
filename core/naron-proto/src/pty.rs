//! Raw PTY WebSocket client (`/ws/tui`) for native Shell, Agent TUI, and Terminal Editor tabs.
//!
//! Runs on its own lightweight tokio thread (same pattern as [`crate::BridgeClient`]):
//! [`PtyClient::send_input`] and [`PtyClient::resize`] queue JSON frames, [`PtyClient::poll`]
//! drains [`PtyEvent`]s, and the `wake` callback triggers a UI repaint on arrival.

use crate::client::Target;
use crate::types::Backend;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PtyKind {
    Agent,
    Shell,
    ExtraShell { id: String },
    /// An announcement in its agent's TUI (`letter`, `recap`), on hosts with the `news` feature.
    News { id: String },
    Editor { file: String, editor: Option<String> },
}

impl PtyKind {
    pub fn is_shell(&self) -> bool {
        matches!(self, Self::Shell | Self::ExtraShell { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PtySpec {
    pub target: Target,
    pub cols: u16,
    pub rows: u16,
    pub backend: Backend,
    pub kind: PtyKind,
    pub cwd: Option<String>,
    pub fresh: bool,
    /// Shell tabs: run bash instead of the host's default shell.
    pub bash: bool,
}

impl PtySpec {
    pub fn ws_url(&self) -> String {
        let base = self.target.base_url.trim_end_matches('/');
        let mut params: Vec<(String, String)> = vec![
            ("cols".into(), self.cols.max(20).to_string()),
            ("rows".into(), self.rows.max(2).to_string()),
            ("backend".into(), self.backend.as_str().to_owned()),
        ];
        if let Some(cwd) = self.cwd.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            params.push(("cwd".into(), cwd.to_owned()));
        }
        match &self.kind {
            PtyKind::Agent => {}
            PtyKind::Shell => params.push(("cmd".into(), "shell".into())),
            PtyKind::ExtraShell { id } => {
                params.push(("cmd".into(), "shell".into()));
                params.push(("shellId".into(), id.clone()));
            }
            PtyKind::News { id } => {
                params.push(("cmd".into(), "news".into()));
                params.push(("news".into(), id.clone()));
            }
            PtyKind::Editor { file, editor } => {
                params.push(("cmd".into(), "editor".into()));
                params.push(("file".into(), file.clone()));
                if let Some(ed) = editor.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                    params.push(("editor".into(), ed.to_owned()));
                }
            }
        }
        if self.bash && self.kind.is_shell() {
            params.push(("shell".into(), "bash".into()));
        }
        if self.fresh {
            params.push(("fresh".into(), "1".into()));
        }
        let query = params
            .into_iter()
            .map(|(k, v)| format!("{}={}", pct_encode(&k), pct_encode(&v)))
            .collect::<Vec<_>>()
            .join("&");
        format!("{base}/ws/tui?{query}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PtyEvent {
    Connected,
    Meta { editor: String, file: String, reattached: bool },
    Output { bytes: Vec<u8>, replay: bool },
    Exit { code: Option<i32> },
    Closed { error: Option<String> },
}

enum OutCmd {
    Json(Value),
}

type Wake = Arc<dyn Fn() + Send + Sync>;

pub struct PtyClient {
    out: mpsc::UnboundedSender<OutCmd>,
    events: std::sync::mpsc::Receiver<PtyEvent>,
}

impl PtyClient {
    pub fn connect(spec: PtySpec, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (out_tx, out_rx) = mpsc::unbounded_channel();
        let (ev_tx, ev_rx) = std::sync::mpsc::channel();
        let wake: Wake = Arc::new(wake);
        std::thread::Builder::new()
            .name("naron-pty".into())
            .spawn(move || {
                let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("tokio runtime");
                rt.block_on(run_pty(spec, out_rx, ev_tx, wake));
            })
            .expect("spawn pty thread");
        Self { out: out_tx, events: ev_rx }
    }

    pub fn send_input(&self, data: &str) {
        if !data.is_empty() {
            let _ = self.out.send(OutCmd::Json(json!({"type": "input", "data": data})));
        }
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = self.out.send(OutCmd::Json(json!({"type": "resize", "cols": cols.max(20), "rows": rows.max(2)})));
    }

    pub fn kill(&self) {
        let _ = self.out.send(OutCmd::Json(json!({"type": "kill"})));
    }

    pub fn poll(&self) -> Vec<PtyEvent> {
        self.events.try_iter().collect()
    }
}

async fn run_pty(
    spec: PtySpec,
    mut out: mpsc::UnboundedReceiver<OutCmd>,
    events: std::sync::mpsc::Sender<PtyEvent>,
    wake: Wake,
) {
    let emit = |e: PtyEvent| -> bool {
        let ok = events.send(e).is_ok();
        wake();
        ok
    };
    let url = spec.ws_url();
    let mut req = match url.into_client_request() {
        Ok(r) => r,
        Err(e) => {
            emit(PtyEvent::Closed { error: Some(e.to_string()) });
            return;
        }
    };
    if let Some(tok) = spec.target.token.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        if let Ok(val) = format!("Bearer {tok}").parse() {
            req.headers_mut().insert("Authorization", val);
        }
    }
    let ws = match crate::tls::connect(req, spec.target.fingerprint.as_deref()).await {
        Ok(ws) => ws,
        Err(e) => {
            emit(PtyEvent::Closed { error: Some(e.to_string()) });
            return;
        }
    };
    if !emit(PtyEvent::Connected) {
        return;
    }
    let (mut sink, mut stream) = ws.split();
    let mut error: Option<String> = None;
    loop {
        tokio::select! {
            msg = stream.next() => match msg {
                Some(Ok(Message::Text(text))) => {
                    let Ok(v) = serde_json::from_str::<Value>(&text) else { continue };
                    let kind = v.get("type").and_then(Value::as_str).unwrap_or("");
                    let ev = match kind {
                        "tui:meta" => Some(PtyEvent::Meta {
                            editor: v.get("editor").and_then(Value::as_str).unwrap_or("").to_owned(),
                            file: v.get("file").and_then(Value::as_str).unwrap_or("").to_owned(),
                            reattached: v.get("reattached").and_then(Value::as_bool).unwrap_or(false),
                        }),
                        "tui:output" | "output" => v
                            .get("data")
                            .and_then(Value::as_str)
                            .map(|b64| PtyEvent::Output {
                                bytes: decode_base64(b64),
                                replay: v.get("replay").and_then(Value::as_bool).unwrap_or(false),
                            }),
                        "tui:exit" | "exit" => Some(PtyEvent::Exit {
                            code: v.get("code").and_then(Value::as_i64).map(|c| c as i32),
                        }),
                        _ => None,
                    };
                    if let Some(ev) = ev {
                        if !emit(ev) {
                            break;
                        }
                    }
                }
                Some(Ok(Message::Binary(bin))) => {
                    if !emit(PtyEvent::Output { bytes: bin.to_vec(), replay: false }) {
                        break;
                    }
                }
                Some(Ok(Message::Close(_))) | None => break,
                Some(Ok(_)) => {}
                Some(Err(e)) => {
                    error = Some(e.to_string());
                    break;
                }
            },
            cmd = out.recv() => match cmd {
                Some(OutCmd::Json(val)) => {
                    if sink.send(Message::Text(val.to_string().into())).await.is_err() {
                        break;
                    }
                }
                None => {
                    let _ = sink.send(Message::Close(None)).await;
                    return;
                }
            }
        }
    }
    emit(PtyEvent::Closed { error });
}

fn pct_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Minimal standard Base64 decoder (ignores whitespace, tolerates unpadded endings).
pub fn decode_base64(input: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            _ => continue,
        };
        buf = (buf << 6) | u32::from(val);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    out
}

/// Standard padded Base64.
pub fn encode_base64(bytes: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { TABLE[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_pty_urls() {
        let spec = PtySpec {
            target: Target { base_url: "ws://127.0.0.1:8787/".into(), token: Some("abc 123".into()), fingerprint: None },
            cols: 90,
            rows: 30,
            backend: Backend::Claude,
            kind: PtyKind::Editor { file: "/tmp/a b.rs".into(), editor: Some("micro".into()) },
            cwd: Some("/home/u/proj".into()),
            fresh: true,
            bash: true,
        };
        let url = spec.ws_url();
        assert!(url.starts_with("ws://127.0.0.1:8787/ws/tui?"));
        assert!(url.contains("cols=90&rows=30&backend=claude"));
        assert!(url.contains("cmd=editor&file=%2Ftmp%2Fa%20b.rs&editor=micro"));
        assert!(url.contains("fresh=1"));
        assert!(!url.contains("token="));

        let shell = PtySpec { kind: PtyKind::Shell, ..spec.clone() }.ws_url();
        assert!(shell.contains("cmd=shell") && !shell.contains("shellId="));
        assert!(shell.contains("shell=bash") && !url.contains("shell=bash"), "bash is for shell tabs only");
        let extra = PtySpec { kind: PtyKind::ExtraShell { id: "client-2".into() }, ..spec }.ws_url();
        assert!(extra.contains("cmd=shell&shellId=client-2"));
        assert!(extra.contains("fresh=1"));
    }

    #[test]
    fn base64_round_trips_binary() {
        assert_eq!(encode_base64(b"Hi"), "SGk=");
        for len in 0..7 {
            let bytes: Vec<u8> = (0..len).map(|i| 255 - i * 40).collect();
            assert_eq!(decode_base64(&encode_base64(&bytes)), bytes);
        }
    }

    #[test]
    fn decodes_base64_chunks() {
        assert_eq!(decode_base64("SGVsbG8sIHdvcmxkIQ=="), b"Hello, world!");
        assert_eq!(decode_base64("G1szMW1yZWQbWzBt"), b"\x1b[31mred\x1b[0m");
        assert_eq!(decode_base64(""), b"");
    }
}

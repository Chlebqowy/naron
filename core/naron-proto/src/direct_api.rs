//! Direct HTTPS streaming client for Anthropic, OpenAI, Google Gemini, and OpenAI-compatible APIs.
//!
//! Uses `tokio` + `tokio-rustls` + `webpki-roots` (already in `naron-proto`) so Naron Native can
//! chat directly with provider APIs without Termux, a PC bridge, or vendor CLIs.

use crate::tls;
use crate::types::{Backend, ModelInfo, Usage};
use rustls::pki_types::ServerName;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::sync::oneshot;
use tokio_rustls::TlsConnector;

/// Which direct API wire protocol to speak.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ApiProvider {
    /// Google Gemini API (`generativelanguage.googleapis.com`). Maps to `Backend::Agy`.
    Gemini,
    /// Anthropic Messages API (`api.anthropic.com`). Maps to `Backend::Claude`.
    Anthropic,
    /// OpenAI Chat Completions API (`api.openai.com`). Maps to `Backend::Codex`.
    OpenAi,
    /// Moonshot AI's OpenAI-compatible Kimi API.
    Kimi,
    /// User-supplied OpenAI-compatible endpoint (OpenRouter, Groq, Ollama, etc.). Maps to `Backend::Local`.
    Custom,
}

impl ApiProvider {
    pub const ALL: [ApiProvider; 5] = [
        ApiProvider::Gemini,
        ApiProvider::Anthropic,
        ApiProvider::OpenAi,
        ApiProvider::Kimi,
        ApiProvider::Custom,
    ];

    pub fn from_backend(b: Backend) -> Self {
        match b {
            Backend::Agy => Self::Gemini,
            Backend::Claude => Self::Anthropic,
            Backend::Codex => Self::OpenAi,
            Backend::Kimi => Self::Kimi,
            Backend::Local => Self::Custom,
        }
    }

    pub fn backend(self) -> Backend {
        match self {
            Self::Gemini => Backend::Agy,
            Self::Anthropic => Backend::Claude,
            Self::OpenAi => Backend::Codex,
            Self::Kimi => Backend::Kimi,
            Self::Custom => Backend::Local,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Gemini => "gemini",
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
            Self::Kimi => "kimi",
            Self::Custom => "custom",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Gemini => "Google Gemini API",
            Self::Anthropic => "Anthropic API",
            Self::OpenAi => "OpenAI API",
            Self::Kimi => "Moonshot Kimi API",
            Self::Custom => "Custom OpenAI-compatible API",
        }
    }

    pub fn default_base_url(self) -> &'static str {
        match self {
            Self::Gemini => "https://generativelanguage.googleapis.com",
            Self::Anthropic => "https://api.anthropic.com",
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Kimi => "https://api.moonshot.ai/v1",
            Self::Custom => "",
        }
    }

    pub fn default_model(self) -> &'static str {
        match self {
            Self::Gemini => "gemini-4-neon",
            Self::Anthropic => "claude-sonnet-5-6",
            Self::OpenAi => "gpt-6.2-sol",
            Self::Kimi => "kimi-k2.5",
            Self::Custom => "",
        }
    }

    /// Suggested models for the composer model picker when using Direct API mode.
    pub fn preset_models(self) -> Vec<ModelInfo> {
        let pairs: &[(&str, &str)] = match self {
            Self::Gemini => &[
                ("gemini-4-neon", "Gemini Neon"),
                ("gemini-helium", "Gemini Helium"),
                ("gemini-3-pro", "Gemini 3 Pro"),
                ("gemini-3-flash", "Gemini 3 Flash"),
            ],
            Self::Anthropic => &[
                ("claude-sonnet-5-6", "Claude Sonnet 5.6"),
                ("claude-opus-5-6", "Claude Opus 5.6"),
                ("claude-haiku-5-5", "Claude Haiku 5.5"),
                ("claude-fable-5-2", "Claude Fable 5.2"),
                (
                    "claude-mythos-5-2",
                    "Claude Mythos 5.2 (verified organizations only)",
                ),
                ("claude-opus-5-5", "Claude Opus 5.5"),
                ("claude-sonnet-5-5", "Claude Sonnet 5.5"),
                ("claude-fable-5-1", "Claude Fable 5.1"),
                ("claude-fable-5", "Claude Fable 5"),
                ("claude-opus-5", "Claude Opus 5"),
                ("claude-sonnet-5", "Claude Sonnet 5"),
                ("claude-opus-4-8", "Claude Opus 4.8"),
                ("claude-opus-4-7", "Claude Opus 4.7"),
                ("claude-opus-4-6", "Claude Opus 4.6"),
                ("claude-sonnet-4-6", "Claude Sonnet 4.6"),
                ("claude-haiku-4-5-20251001", "Claude Haiku 4.5"),
            ],
            Self::OpenAi => &[
                ("gpt-6.2-sol", "GPT-6.2 Sol"),
                ("gpt-6.2-astra", "GPT-6.2 Astra"),
                ("gpt-6.1-terra", "GPT-6.1 Terra"),
            ],
            Self::Kimi => &[
                ("kimi-k2.5", "Kimi K2.5"),
                ("kimi-k2-0905-preview", "Kimi K2"),
            ],
            Self::Custom => &[],
        };
        pairs
            .iter()
            .map(|(id, name)| ModelInfo {
                id: (*id).to_owned(),
                name: (*name).to_owned(),
                ..Default::default()
            })
            .collect()
    }
}

/// One message in the conversation history sent to a direct API.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiMessage {
    /// `"user"` or `"assistant"`.
    pub role: String,
    pub text: String,
}

/// Request configuration for a single direct API turn.
#[derive(Debug, Clone)]
pub struct ApiRequest {
    pub provider: ApiProvider,
    pub api_key: String,
    pub base_url: String,
    pub model: String,
    pub messages: Vec<ApiMessage>,
}

/// Streaming events produced by [`DirectApiStream`].
#[derive(Debug, Clone)]
pub enum ApiEvent {
    AgentChunk(String),
    ThoughtChunk(String),
    Usage(Usage),
    Done,
    Error(String),
}

/// Handle to one in-flight direct API streaming request.
pub struct DirectApiStream {
    rx: Receiver<ApiEvent>,
    cancel: Option<oneshot::Sender<()>>,
}

impl DirectApiStream {
    pub fn start<F>(req: ApiRequest, wake: F) -> Self
    where
        F: Fn() + Send + Sync + 'static,
    {
        let (tx, rx) = mpsc::channel();
        let (cancel_tx, cancel_rx) = oneshot::channel();
        std::thread::Builder::new()
            .name("naron-direct-api".into())
            .spawn(move || {
                let rt = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => rt,
                    Err(e) => {
                        let _ = tx.send(ApiEvent::Error(format!("Failed to start runtime: {e}")));
                        wake();
                        return;
                    }
                };
                rt.block_on(async move {
                    tokio::select! {
                        _ = cancel_rx => {}
                        res = run_request(&req, &tx, &wake) => {
                            match res {
                                Ok(()) => { let _ = tx.send(ApiEvent::Done); }
                                Err(msg) => { let _ = tx.send(ApiEvent::Error(msg)); }
                            }
                            wake();
                        }
                    }
                });
            })
            .expect("spawn naron-direct-api thread");

        Self {
            rx,
            cancel: Some(cancel_tx),
        }
    }

    pub fn poll(&self) -> Vec<ApiEvent> {
        let mut out = Vec::new();
        while let Ok(ev) = self.rx.try_recv() {
            out.push(ev);
        }
        out
    }

    pub fn cancel(&mut self) {
        if let Some(tx) = self.cancel.take() {
            let _ = tx.send(());
        }
    }
}

impl Drop for DirectApiStream {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// The longest a key test may take, from looking up the host to the last byte.
const PROBE_TIMEOUT: Duration = Duration::from_secs(20);

/// What went wrong in a key test, so the UI can say what to do about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProbeFailure {
    /// The provider refused the key.
    KeyRejected,
    /// The provider could not be reached.
    Unreachable,
    TimedOut,
    Other,
}

/// A failed key test: its kind and the technical message (never the key).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProbeError {
    pub kind: ProbeFailure,
    pub message: String,
}

impl ProbeError {
    fn new(kind: ProbeFailure, message: impl Into<String>) -> Self {
        Self { kind, message: message.into() }
    }

    /// A reply with an error status. Gemini answers a bad key with 400, not 401.
    fn from_status(status: u16, body: &str) -> Self {
        let message = extract_api_error(status, body);
        let rejected = matches!(status, 401 | 403) || (status == 400 && message.to_ascii_lowercase().contains("api key"));
        Self::new(if rejected { ProbeFailure::KeyRejected } else { ProbeFailure::Other }, message)
    }
}

impl From<String> for ProbeError {
    fn from(message: String) -> Self {
        Self::new(ProbeFailure::Other, message)
    }
}

pub type ProbeResult = Result<Vec<ModelInfo>, ProbeError>;

/// Non-blocking probe that verifies an API key/endpoint and fetches its available models.
pub struct DirectApiProbe {
    rx: Receiver<ProbeResult>,
}

impl DirectApiProbe {
    pub fn start<F>(provider: ApiProvider, api_key: String, base_url: String, wake: F) -> Self
    where
        F: Fn() + Send + Sync + 'static,
    {
        let (tx, rx) = mpsc::channel();
        std::thread::Builder::new()
            .name("naron-direct-api-probe".into())
            .spawn(move || {
                let res = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(rt) => {
                        let res = rt.block_on(probe_within(PROBE_TIMEOUT, provider, &api_key, &base_url));
                        // A stuck DNS lookup would otherwise hold the result back.
                        rt.shutdown_background();
                        res
                    }
                    Err(e) => Err(format!("Failed to start runtime: {e}").into()),
                };
                let _ = tx.send(res);
                wake();
            })
            .expect("spawn naron-direct-api-probe thread");
        Self { rx }
    }

    /// demo: a test that never finishes, without a network.
    pub fn demo() -> Self {
        Self { rx: mpsc::channel().1 }
    }

    pub fn poll(&self) -> Option<ProbeResult> {
        self.rx.try_recv().ok()
    }
}

fn build_models_url_and_headers(
    provider: ApiProvider,
    api_key: &str,
    base_url: &str,
) -> Result<(String, Vec<(String, String)>), String> {
    let base = if base_url.trim().is_empty() {
        provider.default_base_url()
    } else {
        base_url.trim()
    }
    .trim_end_matches('/');
    if base.is_empty() {
        return Err("Enter a Base URL first.".into());
    }
    let key = api_key.trim();
    if key.is_empty() && provider != ApiProvider::Custom {
        return Err(format!("Enter your {} key first.", provider.label()));
    }
    match provider {
        ApiProvider::Anthropic => {
            let root = base
                .strip_suffix("/v1/messages")
                .or_else(|| base.strip_suffix("/v1"))
                .unwrap_or(base);
            Ok((
                format!("{root}/v1/models?limit=100"),
                vec![
                    ("x-api-key".into(), key.to_owned()),
                    ("anthropic-version".into(), "2023-06-01".into()),
                ],
            ))
        }
        ApiProvider::OpenAi | ApiProvider::Kimi | ApiProvider::Custom => {
            let root = base.strip_suffix("/chat/completions").unwrap_or(base);
            let mut headers = Vec::new();
            if !key.is_empty() {
                headers.push(("Authorization".into(), format!("Bearer {key}")));
            }
            Ok((format!("{root}/models"), headers))
        }
        ApiProvider::Gemini => Ok((
            format!("{base}/v1beta/models?pageSize=100"),
            vec![("x-goog-api-key".into(), key.to_owned())],
        )),
    }
}

async fn probe_within(limit: Duration, provider: ApiProvider, api_key: &str, base_url: &str) -> ProbeResult {
    tokio::time::timeout(limit, run_models_probe(provider, api_key, base_url))
        .await
        .unwrap_or_else(|_| Err(ProbeError::new(ProbeFailure::TimedOut, format!("No answer within {} seconds.", limit.as_secs()))))
}

async fn run_models_probe(provider: ApiProvider, api_key: &str, base_url: &str) -> ProbeResult {
    let (url, headers) = build_models_url_and_headers(provider, api_key, base_url)?;
    let parsed = parse_url(&url)?;
    let tcp = TcpStream::connect((parsed.host.as_str(), parsed.port))
        .await
        .map_err(|e| ProbeError::new(ProbeFailure::Unreachable, format!("Could not connect to {}: {e}", parsed.host)))?;

    let (status, body) = if parsed.https {
        let cfg = tls::client_config(None).map_err(|e| format!("TLS setup failed: {e}"))?;
        let connector = TlsConnector::from(cfg);
        let server_name = ServerName::try_from(parsed.host.clone())
            .map_err(|_| format!("Invalid host name: {}", parsed.host))?;
        let tls_stream = connector
            .connect(server_name, tcp)
            .await
            .map_err(|e| ProbeError::new(ProbeFailure::Unreachable, format!("TLS handshake failed: {e}")))?;
        execute_get(tls_stream, &parsed, &headers).await?
    } else {
        if !tcp.peer_addr().is_ok_and(|a| a.ip().is_loopback()) {
            return Err("Plaintext HTTP is only allowed on loopback.".to_owned().into());
        }
        execute_get(tcp, &parsed, &headers).await?
    };

    if !(200..300).contains(&status) {
        return Err(ProbeError::from_status(status, &body));
    }
    Ok(parse_models_json(provider, &body)?)
}

async fn execute_get<S>(
    mut stream: S,
    parsed: &ParsedUrl,
    headers: &[(String, String)],
) -> Result<(u16, String), String>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let host_header =
        if (parsed.https && parsed.port == 443) || (!parsed.https && parsed.port == 80) {
        parsed.host.clone()
    } else {
        format!("{}:{}", parsed.host, parsed.port)
    };
    let mut head = format!(
        "GET {} HTTP/1.1\r\nHost: {}\r\nAccept: application/json\r\nConnection: close\r\n",
        parsed.path_and_query, host_header
    );
    for (k, v) in headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");
    stream
        .write_all(head.as_bytes())
        .await
        .map_err(|e| format!("Failed sending request: {e}"))?;
    stream
        .flush()
        .await
        .map_err(|e| format!("Failed flushing request: {e}"))?;

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader
        .read_line(&mut status_line)
        .await
        .map_err(|e| format!("Failed reading response status: {e}"))?;
    let status = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("Malformed HTTP status: {}", status_line.trim()))?;

    let mut chunked = false;
    loop {
        let mut line = String::new();
        let n = reader
            .read_line(&mut line)
            .await
            .map_err(|e| format!("Failed reading headers: {e}"))?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
            {
                chunked = true;
            }
        }
    }

    let body = read_body_limited(&mut reader, chunked, 512 * 1024).await;
    Ok((status, body))
}

async fn read_body_limited<R: AsyncRead + Unpin>(
    reader: &mut BufReader<R>,
    chunked: bool,
    limit: usize,
) -> String {
    let mut out = Vec::new();
    if chunked {
        while out.len() < limit {
            let mut size_line = String::new();
            if reader.read_line(&mut size_line).await.unwrap_or(0) == 0 {
                break;
            }
            let hex = size_line.trim().split(';').next().unwrap_or("").trim();
            let Ok(size) = usize::from_str_radix(hex, 16) else {
                break;
            };
            if size == 0 {
                break;
            }
            let mut chunk = vec![0u8; size.min(limit.saturating_sub(out.len()))];
            if reader.read_exact(&mut chunk).await.is_err() {
                break;
            }
            out.extend_from_slice(&chunk);
            if size > chunk.len() {
                break;
            }
            let mut crlf = [0u8; 2];
            let _ = reader.read_exact(&mut crlf).await;
        }
    } else {
        let mut buf = [0u8; 4096];
        while out.len() < limit {
            let n = reader.read(&mut buf).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            let take = n.min(limit - out.len());
            out.extend_from_slice(&buf[..take]);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn parse_models_json(provider: ApiProvider, body: &str) -> Result<Vec<ModelInfo>, String> {
    let v: Value =
        serde_json::from_str(body).map_err(|_| "Provider returned invalid JSON.".to_owned())?;
    let mut out = Vec::new();
    match provider {
        ApiProvider::Anthropic => {
            if let Some(arr) = v.get("data").and_then(Value::as_array) {
                for item in arr {
                    let Some(id) = item
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    else {
                        continue;
                    };
                    let name = item
                        .get("display_name")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(id);
                    out.push(ModelInfo {
                        id: id.to_owned(),
                        name: name.to_owned(),
                        ..Default::default()
                    });
                }
            }
        }
        ApiProvider::OpenAi | ApiProvider::Kimi | ApiProvider::Custom => {
            if let Some(arr) = v.get("data").and_then(Value::as_array) {
                for item in arr {
                    let Some(id) = item
                        .get("id")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    else {
                        continue;
                    };
                    out.push(ModelInfo {
                        id: id.to_owned(),
                        name: id.to_owned(),
                        ..Default::default()
                    });
                }
            }
            out.sort_by(|a, b| a.id.cmp(&b.id));
        }
        ApiProvider::Gemini => {
            if let Some(arr) = v.get("models").and_then(Value::as_array) {
                for item in arr {
                    let supports_gen = item
                        .get("supportedGenerationMethods")
                        .and_then(Value::as_array)
                        .is_none_or(|m| m.iter().any(|v| v.as_str() == Some("generateContent")));
                    if !supports_gen {
                        continue;
                    }
                    let Some(raw) = item
                        .get("name")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                    else {
                        continue;
                    };
                    let id = raw.strip_prefix("models/").unwrap_or(raw);
                    let name = item
                        .get("displayName")
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .unwrap_or(id);
                    out.push(ModelInfo {
                        id: id.to_owned(),
                        name: name.to_owned(),
                        ..Default::default()
                    });
                }
            }
        }
    }
    Ok(out)
}

#[derive(Debug, PartialEq, Eq)]
struct ParsedUrl {
    https: bool,
    host: String,
    port: u16,
    path_and_query: String,
}

fn parse_url(raw: &str) -> Result<ParsedUrl, String> {
    let trimmed = raw.trim();
    let (https, rest) = if let Some(r) = trimmed.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        (false, r)
    } else {
        return Err("API URL must start with https:// (or http:// for localhost).".into());
    };
    let (authority, path_and_query) = match rest.find('/') {
        Some(i) => (&rest[..i], rest[i..].to_owned()),
        None => (rest, "/".to_owned()),
    };
    if authority.is_empty() {
        return Err("API URL is missing a host.".into());
    }
    let (host, port) = if let Some(rest_bracket) = authority.strip_prefix('[') {
        let (h, after) = rest_bracket
            .split_once(']')
            .ok_or("Invalid IPv6 host in API URL.")?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse::<u16>().map_err(|_| "Invalid port in API URL.")?,
            None => {
                if https {
                    443
                } else {
                    80
                }
            }
        };
        (h.to_owned(), port)
    } else if let Some((h, p)) = authority.rsplit_once(':') {
        let port = p.parse::<u16>().map_err(|_| "Invalid port in API URL.")?;
        (h.to_owned(), port)
    } else {
        (authority.to_owned(), if https { 443 } else { 80 })
    };
    if !https {
        let is_loopback = host.eq_ignore_ascii_case("localhost")
            || host
                .parse::<std::net::IpAddr>()
                .is_ok_and(|ip| ip.is_loopback());
        if !is_loopback {
            return Err("Remote API endpoints must use https://.".into());
        }
    }
    Ok(ParsedUrl {
        https,
        host,
        port,
        path_and_query,
    })
}

struct BuiltHttp {
    url: String,
    headers: Vec<(String, String)>,
    body: String,
}

fn build_http_request(req: &ApiRequest) -> Result<BuiltHttp, String> {
    let model = if req.model.trim().is_empty() {
        req.provider.default_model()
    } else {
        req.model.trim()
    };
    if model.is_empty() {
        return Err("Set a model ID in Settings → Accounts before chatting.".into());
    }
    let base = if req.base_url.trim().is_empty() {
        req.provider.default_base_url()
    } else {
        req.base_url.trim()
    }
    .trim_end_matches('/');
    if base.is_empty() {
        return Err("Set an API Base URL in Settings → Accounts.".into());
    }
    let key = req.api_key.trim();
    if key.is_empty() && req.provider != ApiProvider::Custom {
        return Err(format!(
            "Add your {} key in Settings → Accounts.",
            req.provider.label()
        ));
    }

    match req.provider {
        ApiProvider::Anthropic => {
            let url = if base.ends_with("/v1/messages") {
                base.to_owned()
            } else if base.ends_with("/v1") {
                format!("{base}/messages")
            } else {
                format!("{base}/v1/messages")
            };
            let messages: Vec<Value> = req
                .messages
                .iter()
                .map(|m| json!({ "role": m.role, "content": m.text }))
                .collect();
            let body = json!({
                "model": model,
                "max_tokens": 8192,
                "stream": true,
                "messages": messages,
            })
            .to_string();
            Ok(BuiltHttp {
                url,
                headers: vec![
                    ("x-api-key".into(), key.to_owned()),
                    ("anthropic-version".into(), "2023-06-01".into()),
                ],
                body,
            })
        }
        ApiProvider::OpenAi | ApiProvider::Kimi | ApiProvider::Custom => {
            let url = if base.ends_with("/chat/completions") {
                base.to_owned()
            } else {
                format!("{base}/chat/completions")
            };
            let messages: Vec<Value> = req
                .messages
                .iter()
                .map(|m| json!({ "role": m.role, "content": m.text }))
                .collect();
            let mut payload = json!({
                "model": model,
                "stream": true,
                "messages": messages,
            });
            if req.provider == ApiProvider::OpenAi {
                payload["stream_options"] = json!({ "include_usage": true });
            }
            let mut headers = Vec::new();
            if !key.is_empty() {
                headers.push(("Authorization".into(), format!("Bearer {key}")));
            }
            Ok(BuiltHttp {
                url,
                headers,
                body: payload.to_string(),
            })
        }
        ApiProvider::Gemini => {
            let url = format!("{base}/v1beta/models/{model}:streamGenerateContent?alt=sse");
            let contents: Vec<Value> = req
                .messages
                .iter()
                .map(|m| {
                    let role = if m.role == "assistant" {
                        "model"
                    } else {
                        "user"
                    };
                    json!({ "role": role, "parts": [{ "text": m.text }] })
                })
                .collect();
            let body = json!({ "contents": contents }).to_string();
            Ok(BuiltHttp {
                url,
                headers: vec![("x-goog-api-key".into(), key.to_owned())],
                body,
            })
        }
    }
}

async fn run_request<F>(req: &ApiRequest, tx: &Sender<ApiEvent>, wake: &F) -> Result<(), String>
where
    F: Fn() + Send + Sync,
{
    let built = build_http_request(req)?;
    let parsed = parse_url(&built.url)?;
    let tcp = TcpStream::connect((parsed.host.as_str(), parsed.port))
        .await
        .map_err(|e| format!("Could not connect to {}: {e}", parsed.host))?;

    if parsed.https {
        let cfg = tls::client_config(None).map_err(|e| format!("TLS setup failed: {e}"))?;
        let connector = TlsConnector::from(cfg);
        let server_name = ServerName::try_from(parsed.host.clone())
            .map_err(|_| format!("Invalid host name: {}", parsed.host))?;
        let tls_stream = connector
            .connect(server_name, tcp)
            .await
            .map_err(|e| format!("TLS handshake failed: {e}"))?;
        execute_http(tls_stream, &parsed, &built, req.provider, tx, wake).await
    } else {
        if !tcp.peer_addr().is_ok_and(|a| a.ip().is_loopback()) {
            return Err("Plaintext HTTP is only allowed on loopback.".into());
        }
        execute_http(tcp, &parsed, &built, req.provider, tx, wake).await
    }
}

async fn execute_http<S, F>(
    mut stream: S,
    parsed: &ParsedUrl,
    built: &BuiltHttp,
    provider: ApiProvider,
    tx: &Sender<ApiEvent>,
    wake: &F,
) -> Result<(), String>
where
    S: AsyncRead + AsyncWrite + Unpin,
    F: Fn() + Send + Sync,
{
    let host_header =
        if (parsed.https && parsed.port == 443) || (!parsed.https && parsed.port == 80) {
        parsed.host.clone()
    } else {
        format!("{}:{}", parsed.host, parsed.port)
    };
    let mut head = format!(
        "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nAccept: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n",
        parsed.path_and_query,
        host_header,
        built.body.len(),
    );
    for (k, v) in &built.headers {
        head.push_str(&format!("{k}: {v}\r\n"));
    }
    head.push_str("\r\n");

    stream
        .write_all(head.as_bytes())
        .await
        .map_err(|e| format!("Failed sending request headers: {e}"))?;
    stream
        .write_all(built.body.as_bytes())
        .await
        .map_err(|e| format!("Failed sending request body: {e}"))?;
    stream
        .flush()
        .await
        .map_err(|e| format!("Failed flushing request: {e}"))?;

    let mut reader = BufReader::new(stream);
    let mut status_line = String::new();
    reader
        .read_line(&mut status_line)
        .await
        .map_err(|e| format!("Failed reading response status: {e}"))?;
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| format!("Malformed HTTP status: {}", status_line.trim()))?;

    let mut chunked = false;
    loop {
        let mut line = String::new();
        let n = reader
            .read_line(&mut line)
            .await
            .map_err(|e| format!("Failed reading response headers: {e}"))?;
        if n == 0 || line == "\r\n" || line == "\n" {
            break;
        }
        if let Some((k, v)) = line.split_once(':') {
            if k.trim().eq_ignore_ascii_case("transfer-encoding")
                && v.to_ascii_lowercase().contains("chunked")
            {
                chunked = true;
            }
        }
    }

    if !(200..300).contains(&status_code) {
        let body = read_error_body(&mut reader, chunked).await;
        return Err(extract_api_error(status_code, &body));
    }

    let mut usage = Usage::default();
    let mut sse_buf = String::new();
    if chunked {
        loop {
            let mut size_line = String::new();
            let n = reader
                .read_line(&mut size_line)
                .await
                .map_err(|e| format!("Stream read error: {e}"))?;
            if n == 0 {
                break;
            }
            let hex = size_line.trim().split(';').next().unwrap_or("").trim();
            if hex.is_empty() {
                continue;
            }
            let size = usize::from_str_radix(hex, 16)
                .map_err(|_| format!("Malformed chunk size: {hex}"))?;
            if size == 0 {
                break;
            }
            let mut chunk = vec![0u8; size];
            reader
                .read_exact(&mut chunk)
                .await
                .map_err(|e| format!("Stream chunk read error: {e}"))?;
            let mut crlf = [0u8; 2];
            let _ = reader.read_exact(&mut crlf).await;
            sse_buf.push_str(&String::from_utf8_lossy(&chunk));
            drain_sse_lines(provider, &mut sse_buf, &mut usage, tx, wake)?;
        }
    } else {
        let mut buf = [0u8; 4096];
        loop {
            let n = reader
                .read(&mut buf)
                .await
                .map_err(|e| format!("Stream read error: {e}"))?;
            if n == 0 {
                break;
            }
            sse_buf.push_str(&String::from_utf8_lossy(&buf[..n]));
            drain_sse_lines(provider, &mut sse_buf, &mut usage, tx, wake)?;
        }
    }
    if !sse_buf.trim().is_empty() {
        sse_buf.push('\n');
        drain_sse_lines(provider, &mut sse_buf, &mut usage, tx, wake)?;
    }

    if usage.input_tokens > 0 || usage.output_tokens > 0 {
        usage.turns = 1;
        usage.total_input_tokens = usage.input_tokens;
        usage.total_output_tokens = usage.output_tokens;
        let _ = tx.send(ApiEvent::Usage(usage));
        wake();
    }
    Ok(())
}

async fn read_error_body<R: AsyncRead + Unpin>(reader: &mut BufReader<R>, chunked: bool) -> String {
    let mut out = Vec::new();
    if chunked {
        while out.len() < 16_384 {
            let mut size_line = String::new();
            if reader.read_line(&mut size_line).await.unwrap_or(0) == 0 {
                break;
            }
            let hex = size_line.trim().split(';').next().unwrap_or("").trim();
            let Ok(size) = usize::from_str_radix(hex, 16) else {
                break;
            };
            if size == 0 {
                break;
            }
            let mut chunk = vec![0u8; size.min(16_384)];
            if reader.read_exact(&mut chunk).await.is_err() {
                break;
            }
            out.extend_from_slice(&chunk);
            let mut crlf = [0u8; 2];
            let _ = reader.read_exact(&mut crlf).await;
        }
    } else {
        let mut buf = [0u8; 4096];
        while out.len() < 16_384 {
            let n = reader.read(&mut buf).await.unwrap_or(0);
            if n == 0 {
                break;
            }
            out.extend_from_slice(&buf[..n]);
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn extract_api_error(status: u16, body: &str) -> String {
    if let Ok(v) = serde_json::from_str::<Value>(body) {
        let msg = v
            .get("error")
            .and_then(|e| {
                e.get("message")
                    .and_then(Value::as_str)
                    .or_else(|| e.as_str())
            })
            .or_else(|| v.get("message").and_then(Value::as_str));
        if let Some(m) = msg.filter(|s| !s.trim().is_empty()) {
            return format!("API error ({status}): {}", m.trim());
        }
    }
    let snippet = body.trim();
    if snippet.is_empty() {
        format!("API returned HTTP {status}")
    } else {
        let short: String = snippet.chars().take(240).collect();
        format!("API error ({status}): {short}")
    }
}

fn drain_sse_lines<F>(
    provider: ApiProvider,
    buf: &mut String,
    usage: &mut Usage,
    tx: &Sender<ApiEvent>,
    wake: &F,
) -> Result<(), String>
where
    F: Fn(),
{
    while let Some(nl) = buf.find('\n') {
        let line = buf[..nl].trim_end_matches('\r').to_owned();
        buf.drain(..=nl);
        let Some(data) = line.strip_prefix("data:") else {
            continue;
        };
        let data = data.trim();
        if data.is_empty() || data == "[DONE]" {
            continue;
        }
        let Ok(v) = serde_json::from_str::<Value>(data) else {
            continue;
        };
        let events = parse_sse_json(provider, &v, usage)?;
        if !events.is_empty() {
            for ev in events {
                let _ = tx.send(ev);
            }
            wake();
        }
    }
    Ok(())
}

fn parse_sse_json(
    provider: ApiProvider,
    v: &Value,
    usage: &mut Usage,
) -> Result<Vec<ApiEvent>, String> {
    let mut out = Vec::new();
    match provider {
        ApiProvider::Anthropic => match v.get("type").and_then(Value::as_str).unwrap_or("") {
                "content_block_delta" => {
                    if let Some(delta) = v.get("delta") {
                        match delta.get("type").and_then(Value::as_str).unwrap_or("") {
                            "text_delta" => {
                            if let Some(t) = delta
                                .get("text")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                            {
                                    out.push(ApiEvent::AgentChunk(t.to_owned()));
                                }
                            }
                            "thinking_delta" => {
                            if let Some(t) = delta
                                .get("thinking")
                                .and_then(Value::as_str)
                                .filter(|s| !s.is_empty())
                            {
                                    out.push(ApiEvent::ThoughtChunk(t.to_owned()));
                                }
                            }
                            _ => {}
                        }
                    }
                }
                "message_start" => {
                    if let Some(u) = v.get("message").and_then(|m| m.get("usage")) {
                        if let Some(i) = u.get("input_tokens").and_then(Value::as_u64) {
                            usage.input_tokens = i;
                        }
                        if let Some(o) = u.get("output_tokens").and_then(Value::as_u64) {
                            usage.output_tokens = o;
                        }
                    }
                }
                "message_delta" => {
                if let Some(o) = v
                    .get("usage")
                    .and_then(|u| u.get("output_tokens"))
                    .and_then(Value::as_u64)
                {
                        usage.output_tokens = o;
                    }
                }
                "error" => {
                    let msg = v
                        .get("error")
                        .and_then(|e| e.get("message").and_then(Value::as_str))
                        .unwrap_or("Anthropic stream error");
                    return Err(msg.to_owned());
                }
                _ => {}
        },
        ApiProvider::OpenAi | ApiProvider::Kimi | ApiProvider::Custom => {
            if let Some(err) = v.get("error") {
                let msg = err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("API stream error");
                return Err(msg.to_owned());
            }
            if let Some(delta) = v
                .get("choices")
                .and_then(Value::as_array)
                .and_then(|c| c.first())
                .and_then(|c| c.get("delta"))
            {
                if let Some(r) = delta
                    .get("reasoning_content")
                    .or_else(|| delta.get("reasoning"))
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    out.push(ApiEvent::ThoughtChunk(r.to_owned()));
                }
                if let Some(t) = delta
                    .get("content")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                {
                    out.push(ApiEvent::AgentChunk(t.to_owned()));
                }
            }
            if let Some(u) = v.get("usage") {
                if let Some(i) = u.get("prompt_tokens").and_then(Value::as_u64) {
                    usage.input_tokens = i;
                }
                if let Some(o) = u.get("completion_tokens").and_then(Value::as_u64) {
                    usage.output_tokens = o;
                }
            }
        }
        ApiProvider::Gemini => {
            if let Some(err) = v.get("error") {
                let msg = err
                    .get("message")
                    .and_then(Value::as_str)
                    .unwrap_or("Gemini stream error");
                return Err(msg.to_owned());
            }
            if let Some(parts) = v
                .get("candidates")
                .and_then(Value::as_array)
                .and_then(|c| c.first())
                .and_then(|c| c.get("content"))
                .and_then(|c| c.get("parts"))
                .and_then(Value::as_array)
            {
                for part in parts {
                    let Some(text) = part.get("text").and_then(Value::as_str) else {
                        continue;
                    };
                    if text.is_empty() {
                        continue;
                    }
                    if part.get("thought").and_then(Value::as_bool) == Some(true) {
                        out.push(ApiEvent::ThoughtChunk(text.to_owned()));
                    } else {
                        out.push(ApiEvent::AgentChunk(text.to_owned()));
                    }
                }
            }
            if let Some(u) = v.get("usageMetadata") {
                if let Some(i) = u.get("promptTokenCount").and_then(Value::as_u64) {
                    usage.input_tokens = i;
                }
                if let Some(o) = u.get("candidatesTokenCount").and_then(Value::as_u64) {
                    // Thinking is counted apart but billed as output.
                    usage.output_tokens = o + u.get("thoughtsTokenCount").and_then(Value::as_u64).unwrap_or(0);
                }
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_url_enforces_https_for_remote() {
        assert!(parse_url("http://api.openai.com/v1/chat/completions").is_err());
        let local = parse_url("http://127.0.0.1:11434/v1/chat/completions").unwrap();
        assert!(!local.https);
        assert_eq!(local.port, 11434);
        assert_eq!(local.path_and_query, "/v1/chat/completions");

        let tls = parse_url("https://api.anthropic.com/v1/messages").unwrap();
        assert!(tls.https);
        assert_eq!(tls.host, "api.anthropic.com");
        assert_eq!(tls.port, 443);
    }

    #[test]
    fn sse_parsers_handle_all_providers() {
        let mut usage = Usage::default();
        let evs = parse_sse_json(
            ApiProvider::Anthropic,
            &json!({"type": "content_block_delta", "delta": {"type": "text_delta", "text": "Hello"}}),
            &mut usage,
        )
        .unwrap();
        assert!(matches!(evs.as_slice(), [ApiEvent::AgentChunk(t)] if t == "Hello"));

        let evs = parse_sse_json(
            ApiProvider::OpenAi,
            &json!({"choices": [{"delta": {"content": "World"}}], "usage": {"prompt_tokens": 10, "completion_tokens": 4}}),
            &mut usage,
        )
        .unwrap();
        assert!(matches!(evs.as_slice(), [ApiEvent::AgentChunk(t)] if t == "World"));
        assert_eq!(usage.input_tokens, 10);
        assert_eq!(usage.output_tokens, 4);

        let mut g_usage = Usage::default();
        let evs = parse_sse_json(
            ApiProvider::Gemini,
            &json!({"candidates": [{"content": {"parts": [{"text": "hmm", "thought": true}, {"text": "Hi"}]}}], "usageMetadata": {"promptTokenCount": 7, "candidatesTokenCount": 2, "thoughtsTokenCount": 30}}),
            &mut g_usage,
        )
        .unwrap();
        assert_eq!(evs.len(), 2);
        assert!(matches!(&evs[0], ApiEvent::ThoughtChunk(t) if t == "hmm"));
        assert!(matches!(&evs[1], ApiEvent::AgentChunk(t) if t == "Hi"));
        assert_eq!(g_usage.input_tokens, 7);
        assert_eq!(g_usage.output_tokens, 32);
    }

    #[test]
    fn parse_models_json_handles_all_providers() {
        let a = parse_models_json(
            ApiProvider::Anthropic,
            r#"{"data":[{"id":"claude-sonnet-4-6","display_name":"Claude Sonnet 4.6"}]}"#,
        )
        .unwrap();
        assert_eq!(a.len(), 1);
        assert_eq!(a[0].id, "claude-sonnet-4-6");
        assert_eq!(a[0].name, "Claude Sonnet 4.6");

        let o = parse_models_json(
            ApiProvider::OpenAi,
            r#"{"data":[{"id":"gpt-4.1"},{"id":"gpt-4.1-mini"}]}"#,
        )
        .unwrap();
        assert_eq!(o.len(), 2);
        assert_eq!(o[0].id, "gpt-4.1");

        let g = parse_models_json(
            ApiProvider::Gemini,
            r#"{"models":[{"name":"models/gemini-2.5-flash","displayName":"Gemini 2.5 Flash","supportedGenerationMethods":["generateContent"]},{"name":"models/embedding-001","supportedGenerationMethods":["embedContent"]}]}"#,
        )
        .unwrap();
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].id, "gemini-2.5-flash");
        assert_eq!(g[0].name, "Gemini 2.5 Flash");
    }

    #[test]
    fn default_and_preset_models_are_up_to_date() {
        assert_eq!(ApiProvider::Gemini.default_model(), "gemini-4-neon");
        assert_eq!(ApiProvider::Gemini.preset_models()[0].id, "gemini-4-neon");
        assert_eq!(ApiProvider::OpenAi.default_model(), "gpt-6.2-sol");
        assert_eq!(ApiProvider::OpenAi.preset_models()[0].id, "gpt-6.2-sol");
        assert_eq!(ApiProvider::Anthropic.default_model(), "claude-sonnet-5-6");
        assert_eq!(
            ApiProvider::Anthropic.preset_models()[0].id,
            "claude-sonnet-5-6"
        );
    }

    #[test]
    fn probe_failures_tell_a_bad_key_from_other_errors() {
        let kind = |status, body| ProbeError::from_status(status, body).kind;
        assert_eq!(kind(401, r#"{"error":{"message":"invalid x-api-key"}}"#), ProbeFailure::KeyRejected);
        assert_eq!(kind(403, ""), ProbeFailure::KeyRejected);
        assert_eq!(kind(400, r#"{"error":{"message":"API key not valid. Please pass a valid API key."}}"#), ProbeFailure::KeyRejected);
        assert_eq!(kind(400, r#"{"error":{"message":"bad page size"}}"#), ProbeFailure::Other);
        assert_eq!(kind(429, ""), ProbeFailure::Other);
    }

    /// Runs a key test against a local server that answers `reply` (or never does).
    fn probe_local(reply: Option<&'static str>) -> ProbeResult {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 4096]);
            match reply {
                Some(reply) => stream.write_all(reply.as_bytes()).unwrap(),
                None => std::thread::sleep(Duration::from_millis(400)),
            }
        });
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let result = rt.block_on(probe_within(Duration::from_millis(200), ApiProvider::Custom, "k", &url));
        server.join().unwrap();
        result
    }

    #[test]
    fn probe_reports_models_rejections_and_silence() {
        let ok = probe_local(Some("HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n{\"data\":[{\"id\":\"m1\"}]}")).unwrap();
        assert_eq!(ok[0].id, "m1");
        let bad = probe_local(Some("HTTP/1.1 401 Unauthorized\r\nConnection: close\r\n\r\n{}")).unwrap_err();
        assert_eq!(bad.kind, ProbeFailure::KeyRejected);
        assert_eq!(probe_local(None).unwrap_err().kind, ProbeFailure::TimedOut);
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let gone = rt.block_on(probe_within(Duration::from_secs(5), ApiProvider::Custom, "", &format!("http://127.0.0.1:{port}/v1")));
        assert_eq!(gone.unwrap_err().kind, ProbeFailure::Unreachable);
    }
}

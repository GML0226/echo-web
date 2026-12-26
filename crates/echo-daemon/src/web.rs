//! 网站统计的 daemon 接入：本机 WebSocket 服务（独立线程）+ 主线程状态机。
//!
//! 线程模型：
//! - accept 线程只负责接受连接；每个连接一个短生命周期线程，用阻塞式 tungstenite 收发；
//! - 连接线程把消息通过 mpsc 发回主线程并 `SetEvent` 唤醒 Win32 消息循环；
//! - 主线程独占 `Db`，负责鉴权、去重、批量落盘和 ack，绝不从网络线程直接写库。
//!
//! 只监听 `127.0.0.1`，握手阶段检查路径与 `Origin`；可选 token 在 hello 消息中校验。
//! 同时兼容 Echo Web Time 新协议与 Tai Sentry 旧负载（纯文本 ping / sleep / wake）。

use std::collections::{HashMap, HashSet};
use std::io;
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use base64::{Engine as _, engine::general_purpose::STANDARD};
use echo_core::config::Config;
use echo_core::ipc::WebCaptureStatus;
use echo_core::web::{self, WebClientMessage, WebIconDraft, WebSpan};
use echo_core::Db;
use serde_json::json;
use tungstenite::handshake::server::{ErrorResponse, Request, Response};
use tungstenite::http::StatusCode;
use tungstenite::protocol::Message;
use tungstenite::{accept_hdr, Error as WsError};
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Threading::SetEvent;

use crate::app::Daemon;

const FLUSH_THRESHOLD: usize = 16;
const MAX_PENDING: usize = 5000;
const MAX_ICON_BYTES: usize = 64 * 1024;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_millis(150);
const ACCEPT_SLEEP: Duration = Duration::from_millis(50);

static NEXT_CONN_ID: AtomicU64 = AtomicU64::new(1);

/// 主线程发给某个连接线程的文本或关闭指令。
pub enum WebOutbound {
    Text(String),
    Close,
}

/// 连接线程发给主线程的事件。
pub enum WebInbound {
    Connected {
        conn_id: u64,
        out: Sender<WebOutbound>,
    },
    Text {
        conn_id: u64,
        text: String,
    },
    Closed {
        conn_id: u64,
    },
}

struct WebServer {
    stop: Arc<AtomicBool>,
    accept_thread: Option<JoinHandle<()>>,
}

impl WebServer {
    fn start(port: u16, wake: isize, inbox: Sender<WebInbound>) -> Result<Self, String> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .map_err(|e| format!("绑定 127.0.0.1:{port} 失败：{e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("设置非阻塞监听失败：{e}"))?;
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let handle = thread::Builder::new()
            .name("echo-web-accept".into())
            .stack_size(512 * 1024)
            .spawn(move || accept_loop(listener, thread_stop, wake, inbox))
            .map_err(|e| format!("启动网站统计线程失败：{e}"))?;
        Ok(WebServer {
            stop,
            accept_thread: Some(handle),
        })
    }
}

impl Drop for WebServer {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(handle) = self.accept_thread.take() {
            let _ = handle.join();
        }
    }
}

fn accept_loop(
    listener: TcpListener,
    stop: Arc<AtomicBool>,
    wake: isize,
    inbox: Sender<WebInbound>,
) {
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _peer)) => {
                let conn_inbox = inbox.clone();
                let conn_stop = stop.clone();
                let conn_id = NEXT_CONN_ID.fetch_add(1, Ordering::Relaxed);
                let spawned = thread::Builder::new()
                    .name(format!("echo-web-{conn_id}"))
                    .stack_size(512 * 1024)
                    .spawn(move || serve_connection(stream, conn_id, conn_stop, wake, conn_inbox));
                if let Err(e) = spawned {
                    echo_core::log_warn!("启动网站统计连接线程失败：{e}");
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => thread::sleep(ACCEPT_SLEEP),
            Err(e) => {
                echo_core::log_warn!("网站统计监听出错：{e}");
                thread::sleep(Duration::from_millis(250));
            }
        }
    }
}

fn configure_connection(stream: &TcpStream, read_timeout: Duration) -> io::Result<()> {
    // Windows 的 accept 会继承监听 socket 的非阻塞模式。必须切回阻塞模式，
    // 否则空闲连接的 read 会立即返回 WouldBlock，绕过读超时并持续占用 CPU。
    stream.set_nonblocking(false)?;
    stream.set_read_timeout(Some(read_timeout))?;
    stream.set_write_timeout(Some(HANDSHAKE_TIMEOUT))
}

fn serve_connection(
    stream: TcpStream,
    conn_id: u64,
    stop: Arc<AtomicBool>,
    wake: isize,
    inbox: Sender<WebInbound>,
) {
    if let Err(e) = configure_connection(&stream, HANDSHAKE_TIMEOUT) {
        echo_core::log_warn!("配置网站统计连接失败：{e}");
        return;
    }
    let _ = stream.set_nodelay(true);
    let handshake = accept_hdr(stream, |req: &Request, resp: Response| {
        let path = req.uri().path();
        if path != "/echo-web" && path != "/TaiWebSentry" {
            return Err(reject(404, "Not Found"));
        }
        let origin = req.headers().get("origin").and_then(|v| v.to_str().ok());
        if !origin_allowed(origin) {
            return Err(reject(403, "Forbidden"));
        }
        Ok(resp)
    });
    let mut ws = match handshake {
        Ok(ws) => ws,
        Err(e) => {
            echo_core::log_warn!("网站统计握手失败：{e}");
            return;
        }
    };
    if let Err(e) = ws.get_ref().set_read_timeout(Some(POLL_INTERVAL)) {
        echo_core::log_warn!("设置网站统计读超时失败：{e}");
        return;
    }

    let (out_tx, out_rx) = mpsc::channel::<WebOutbound>();
    if inbox
        .send(WebInbound::Connected {
            conn_id,
            out: out_tx,
        })
        .is_err()
    {
        return;
    }
    notify_wake(wake);

    loop {
        if stop.load(Ordering::Relaxed) {
            break;
        }
        loop {
            match out_rx.try_recv() {
                Ok(WebOutbound::Text(text)) => {
                    if ws.send(Message::text(text)).is_err() {
                        finish_connection(conn_id, &inbox, wake);
                        return;
                    }
                }
                Ok(WebOutbound::Close) => {
                    let _ = ws.close(None);
                    let _ = ws.flush();
                    finish_connection(conn_id, &inbox, wake);
                    return;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        match ws.read() {
            Ok(Message::Text(text)) => {
                let text = text.as_str().to_string();
                if inbox
                    .send(WebInbound::Text { conn_id, text })
                    .is_err()
                {
                    break;
                }
                notify_wake(wake);
            }
            Ok(Message::Ping(payload)) => {
                let _ = ws.send(Message::Pong(payload));
                let _ = ws.flush();
            }
            Ok(Message::Pong(_)) => {}
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(WsError::Io(e))
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            Err(WsError::ConnectionClosed | WsError::AlreadyClosed) => break,
            Err(e) => {
                echo_core::log_warn!("网站统计连接出错：{e}");
                break;
            }
        }
    }
    let _ = ws.close(None);
    finish_connection(conn_id, &inbox, wake);
}

fn finish_connection(conn_id: u64, inbox: &Sender<WebInbound>, wake: isize) {
    let _ = inbox.send(WebInbound::Closed { conn_id });
    notify_wake(wake);
}

fn reject(status: u16, message: &str) -> ErrorResponse {
    let mut response = ErrorResponse::new(Some(message.to_string()));
    *response.status_mut() = StatusCode::from_u16(status).unwrap_or(StatusCode::BAD_REQUEST);
    response
}

/// 允许没有 Origin 的本机测试客户端，以及浏览器扩展页面；普通网页一律拒绝。
fn origin_allowed(origin: Option<&str>) -> bool {
    match origin {
        None => true,
        Some(value) => {
            let value = value.trim();
            value.starts_with("chrome-extension://")
                || value.starts_with("moz-extension://")
                || value.starts_with("safari-web-extension://")
        }
    }
}

fn notify_wake(wake: isize) {
    if wake != 0 {
        // SAFETY: wake 来自 Daemon 持有的有效事件句柄，进程退出前一直有效。
        unsafe { SetEvent(wake as HANDLE) };
    }
}

struct Client {
    out: Sender<WebOutbound>,
    authorized: bool,
    browser: String,
}

struct PendingWebEvent {
    span: WebSpan,
    conn_id: u64,
}

/// 主线程上的网站统计状态：连接、待落盘队列与 sleep/wake 广播。
pub struct WebManager {
    tx: Sender<WebInbound>,
    rx: Receiver<WebInbound>,
    _server: Option<WebServer>,
    clients: HashMap<u64, Client>,
    pending: Vec<PendingWebEvent>,
    pending_ids: HashSet<String>,
    active: bool,
    paused_at: Option<i64>,
    state_initialized: bool,
    listening: bool,
    data_revision: u64,
}

impl WebManager {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel();
        WebManager {
            tx,
            rx,
            _server: None,
            clients: HashMap::new(),
            pending: Vec::new(),
            pending_ids: HashSet::new(),
            active: false,
            paused_at: None,
            state_initialized: false,
            listening: false,
            data_revision: 0,
        }
    }

    pub fn start(&mut self, port: u16, wake: isize) -> bool {
        if self.listening {
            return true;
        }
        match WebServer::start(port, wake, self.tx.clone()) {
            Ok(server) => {
                self._server = Some(server);
                self.listening = true;
                self.state_initialized = false;
                true
            }
            Err(e) => {
                echo_core::log_warn!("{e}");
                self.listening = false;
                false
            }
        }
    }

    pub fn stop(&mut self) {
        self._server = None;
        self.listening = false;
        self.clients.clear();
        self.state_initialized = false;
        self.paused_at = None;
    }

    pub fn status(&self) -> WebCaptureStatus {
        WebCaptureStatus {
            listening: self.listening,
            active: self.active,
            connections: self.clients.values().filter(|client| client.authorized).count(),
            data_revision: self.data_revision,
        }
    }

    /// 记录当前是否应该计时；变化时向所有连接广播 sleep / wake。
    pub fn set_active(&mut self, active: bool, now: i64) {
        if self.state_initialized && self.active == active {
            return;
        }
        self.paused_at = (self.state_initialized && self.active && !active).then_some(now);
        self.active = active;
        self.state_initialized = true;
        self.broadcast(if active { "wake" } else { "sleep" });
    }

    pub fn tick(&mut self, db: &mut Db, config: &Config, active: bool, now: i64) {
        self.set_active(active, now);
        self.process_inbox(db, config, now);
        self.flush(db, now);
    }

    pub fn on_wake(&mut self, db: &mut Db, config: &Config, active: bool, now: i64) {
        self.set_active(active, now);
        self.process_inbox(db, config, now);
        if self.pending.len() >= FLUSH_THRESHOLD {
            self.flush(db, now);
        }
    }

    pub fn flush_now(&mut self, db: &mut Db, now: i64) {
        self.flush(db, now);
    }

    /// 删除全部数据时丢掉未落盘片段；通知扩展这些事件已被丢弃，避免重发。
    pub fn discard_pending(&mut self) {
        self.data_revision = self.data_revision.wrapping_add(1);
        let mut by_conn: HashMap<u64, Vec<String>> = HashMap::new();
        for pending in self.pending.drain(..) {
            self.pending_ids.remove(&pending.span.event_id);
            by_conn
                .entry(pending.conn_id)
                .or_default()
                .push(pending.span.event_id);
        }
        for (conn_id, ids) in by_conn {
            self.send_json(
                conn_id,
                json!({"type": "ack", "eventIds": ids, "discarded": true}),
            );
        }
    }

    fn process_inbox(&mut self, db: &mut Db, config: &Config, now: i64) {
        loop {
            match self.rx.try_recv() {
                Ok(inbound) => self.handle_inbound(inbound, db, config, now),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
            }
        }
    }

    fn handle_inbound(&mut self, inbound: WebInbound, db: &mut Db, config: &Config, now: i64) {
        match inbound {
            WebInbound::Connected { conn_id, out } => {
                let authorized = config.web.token.trim().is_empty();
                self.clients.insert(
                    conn_id,
                    Client {
                        out,
                        authorized,
                        browser: String::new(),
                    },
                );
                if !self.active {
                    self.send_text(conn_id, "sleep".into());
                }
            }
            WebInbound::Closed { conn_id } => {
                self.clients.remove(&conn_id);
            }
            WebInbound::Text { conn_id, text } => {
                if !self.clients.contains_key(&conn_id) {
                    return;
                }
                match web::parse_client_message(&text) {
                    WebClientMessage::Hello { token, browser, .. } => {
                        self.handle_hello(conn_id, &token, browser, config);
                    }
                    WebClientMessage::Ping => {
                        self.send_json(
                            conn_id,
                            json!({"type": "pong", "ts": now.saturating_mul(1000)}),
                        );
                    }
                    WebClientMessage::Events(drafts) => {
                        self.handle_events(conn_id, &drafts, db, config, now);
                    }
                    WebClientMessage::Icons(icons) => {
                        if self.require_authorized(conn_id) {
                            self.handle_icons(&icons, db, now);
                        }
                    }
                    WebClientMessage::SiteName(site) => {
                        let host = site.host.strip_prefix("www.").unwrap_or(&site.host);
                        if self.require_authorized(conn_id)
                            && self.active
                            && config.web.is_domain_allowed(host)
                        {
                            match db.upsert_web_site_name(&site) {
                                Ok(written) if written > 0 => {
                                    self.data_revision = self.data_revision.wrapping_add(1);
                                }
                                Ok(_) => {}
                                Err(e) => echo_core::log_warn!("保存网站名称失败：{e}"),
                            }
                        }
                    }
                    WebClientMessage::Unknown => {}
                }
            }
        }
    }

    /// 网站图标：扩展以 base64 上报 32px PNG；校验通过后按主域名缓存，失败静默忽略。
    fn handle_icons(&mut self, icons: &[WebIconDraft], db: &mut Db, now: i64) {
        let mut valid = Vec::new();
        for icon in icons {
            let Ok(bytes) = STANDARD.decode(icon.png_base64.as_bytes()) else {
                continue;
            };
            if bytes.len() < 8
                || bytes.len() > MAX_ICON_BYTES
                || bytes[..8] != [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]
            {
                continue;
            }
            valid.push((icon.domain.clone(), bytes));
        }
        if valid.is_empty() {
            return;
        }
        match db.upsert_web_icons(&valid, now) {
            Ok(written) if written > 0 => self.data_revision = self.data_revision.wrapping_add(1),
            Ok(_) => {}
            Err(e) => echo_core::log_warn!("保存网站图标失败：{e}"),
        }
    }

    fn handle_hello(&mut self, conn_id: u64, token: &str, browser: String, config: &Config) {
        let expected = config.web.token.trim();
        if !expected.is_empty() && token.trim() != expected {
            self.send_json(
                conn_id,
                json!({
                    "type": "error",
                    "code": "unauthorized",
                    "message": "token 不匹配"
                }),
            );
            self.close_client(conn_id);
            self.clients.remove(&conn_id);
            return;
        }
        if let Some(client) = self.clients.get_mut(&conn_id) {
            client.authorized = true;
            client.browser = browser;
        }
        self.send_json(
            conn_id,
            json!({
                "type": "hello_ack",
                "protocol": 1,
                "server": "EchoDaemon",
                "siteNames": true,
                "state": if self.active { "active" } else { "sleep" },
                "tokenOk": true
            }),
        );
        if !self.active {
            self.send_text(conn_id, "sleep".into());
        }
    }

    fn handle_events(
        &mut self,
        conn_id: u64,
        drafts: &[web::WebEventDraft],
        db: &mut Db,
        config: &Config,
        now: i64,
    ) {
        if !self.require_authorized(conn_id) {
            return;
        }
        let client = &self.clients[&conn_id];
        let mut discard_ids = Vec::new();
        for draft in drafts {
            let Some(mut span) = web::make_span(draft, now, config.web.store_titles) else {
                if let Some(id) = draft.event_id.as_deref().map(str::trim).filter(|id| !id.is_empty()) {
                    discard_ids.push(id.to_string());
                }
                continue;
            };
            // 去重优先。已经排队的片段仍由落盘后的 ACK 确认。
            if self.pending_ids.contains(&span.event_id) {
                continue;
            }
            if !self.active {
                // 扩展收到 sleep 后才会结算当前页。保留暂停之前的部分，
                // 同时裁掉控制消息在浏览器与后台之间传递的这段时间。
                let Some(end) = self.paused_at
                    .map(|paused_at| span.end_ts.min(paused_at))
                    .filter(|end| *end > span.start_ts)
                else {
                    discard_ids.push(span.event_id);
                    continue;
                };
                span.end_ts = end;
                span.duration = end - span.start_ts;
            }
            if !config.web.is_domain_allowed(&span.domain) {
                discard_ids.push(span.event_id);
                continue;
            }
            if span.browser.is_empty() {
                span.browser.clone_from(&client.browser);
            }
            if self.pending.len() >= MAX_PENDING {
                echo_core::log_warn!("网站统计待落盘队列已满，暂不接收新片段");
                break;
            }
            self.pending_ids.insert(span.event_id.clone());
            self.pending.push(PendingWebEvent { span, conn_id });
        }
        if !discard_ids.is_empty() {
            self.send_json(
                conn_id,
                json!({"type": "ack", "eventIds": discard_ids, "discarded": true}),
            );
        }
        if self.pending.len() >= FLUSH_THRESHOLD {
            self.flush(db, now);
        }
    }

    fn flush(&mut self, db: &mut Db, now: i64) {
        if self.pending.is_empty() {
            return;
        }
        let spans: Vec<WebSpan> = self.pending.iter().map(|p| p.span.clone()).collect();
        match db.insert_web_spans(&spans, now) {
            Ok(inserted) => {
                if inserted > 0 {
                    self.data_revision = self.data_revision.wrapping_add(1);
                }
                let mut by_conn: HashMap<u64, Vec<String>> = HashMap::new();
                for pending in self.pending.drain(..) {
                    self.pending_ids.remove(&pending.span.event_id);
                    by_conn
                        .entry(pending.conn_id)
                        .or_default()
                        .push(pending.span.event_id);
                }
                for (conn_id, ids) in by_conn {
                    self.send_json(
                        conn_id,
                        json!({"type": "ack", "eventIds": ids, "discarded": false}),
                    );
                }
            }
            Err(e) => {
                echo_core::log_warn!("网站统计落盘失败，稍后重试：{e}");
            }
        }
    }

    fn broadcast(&self, text: &str) {
        for client in self.clients.values() {
            let _ = client.out.send(WebOutbound::Text(text.to_string()));
        }
    }

    fn send_text(&self, conn_id: u64, text: String) {
        if let Some(client) = self.clients.get(&conn_id) {
            let _ = client.out.send(WebOutbound::Text(text));
        }
    }

    fn send_json(&self, conn_id: u64, value: serde_json::Value) {
        if let Ok(text) = serde_json::to_string(&value) {
            self.send_text(conn_id, text);
        }
    }

    fn close_client(&self, conn_id: u64) {
        if let Some(client) = self.clients.get(&conn_id) {
            let _ = client.out.send(WebOutbound::Close);
        }
    }

    fn require_authorized(&mut self, conn_id: u64) -> bool {
        let Some(client) = self.clients.get(&conn_id) else {
            return false;
        };
        if client.authorized {
            return true;
        }
        self.send_json(
            conn_id,
            json!({"type":"error","code":"unauthorized","message":"需要 token"}),
        );
        self.close_client(conn_id);
        self.clients.remove(&conn_id);
        false
    }
}

impl Daemon {
    fn web_active(&self) -> bool {
        self.config.web.enabled && self.rec.is_recording() && !self.rec.is_away()
    }

    pub(crate) fn start_web(&mut self) {
        if self.config.web.enabled {
            let port = self.config.web.listen_port();
            let wake = self.web_wake.0 as isize;
            if self.web.start(port, wake) {
                echo_core::log_info!("网站统计监听 127.0.0.1:{port}（/echo-web）");
            }
        }
        let active = self.web_active();
        self.web.set_active(active, crate::win::now_unix());
    }

    pub(crate) fn restart_web(&mut self) {
        self.web.stop();
        if self.config.web.enabled {
            let port = self.config.web.listen_port();
            let wake = self.web_wake.0 as isize;
            if self.web.start(port, wake) {
                echo_core::log_info!("网站统计监听 127.0.0.1:{port}（/echo-web）");
            }
        }
        let active = self.web_active();
        self.web.set_active(active, crate::win::now_unix());
    }

    pub(crate) fn web_tick(&mut self, now: i64) {
        let active = self.web_active();
        self.web.tick(&mut self.db, &self.config, active, now);
    }

    pub(crate) fn sync_web_state(&mut self, now: i64) {
        let active = self.web_active();
        self.web.tick(&mut self.db, &self.config, active, now);
    }

    pub(crate) fn on_web_wake(&mut self, now: i64) {
        let active = self.web_active();
        self.web.on_wake(&mut self.db, &self.config, active, now);
    }

    pub(crate) fn reset_web_data(&mut self) {
        self.web.discard_pending();
    }

    pub(crate) fn shutdown_web(&mut self, now: i64) {
        self.web.set_active(false, now);
        self.web.flush_now(&mut self.db, now);
        self.web.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins_allow_extensions_and_local_clients_only() {
        assert!(origin_allowed(None));
        assert!(origin_allowed(Some("chrome-extension://abcdef")));
        assert!(origin_allowed(Some("moz-extension://1234-5678")));
        assert!(!origin_allowed(Some("https://evil.example")));
        assert!(!origin_allowed(Some("http://127.0.0.1:19808")));
        assert!(!origin_allowed(Some("null")));
    }

    #[test]
    fn rejects_have_requested_status() {
        assert_eq!(reject(403, "Forbidden").status(), StatusCode::FORBIDDEN);
        assert_eq!(reject(404, "Not Found").status(), StatusCode::NOT_FOUND);
        assert_eq!(reject(1000, "Bad").status(), StatusCode::BAD_REQUEST);
    }

    #[test]
    fn site_names_refresh_the_ui_when_an_authorized_site_changes() {
        let mut manager = WebManager::new();
        let mut db = Db::open_in_memory().unwrap();
        let mut config = Config::default();
        config.web.token = "required".into();
        manager.set_active(true, 100);
        let report = || WebInbound::Text {
            conn_id: 1,
            text: r#"{"type":"site_name","host":"www.example.test","name":"Example Journal"}"#.into(),
        };
        let (out, _replies) = mpsc::channel();
        manager.handle_inbound(WebInbound::Connected { conn_id: 1, out }, &mut db, &config, 100);
        manager.handle_inbound(report(), &mut db, &config, 100);
        assert_eq!(manager.status().data_revision, 0);
        assert!(db.web_site_identity("example.test").unwrap().name.is_none());

        let (out, _replies) = mpsc::channel();
        manager.handle_inbound(WebInbound::Connected { conn_id: 1, out }, &mut db, &config, 101);
        manager.handle_hello(1, "required", "Chrome".into(), &config);
        manager.handle_inbound(report(), &mut db, &config, 101);
        manager.handle_inbound(report(), &mut db, &config, 102);
        assert_eq!(manager.status().data_revision, 1);
        assert_eq!(db.web_site_identity("example.test").unwrap().name.as_deref(), Some("Example Journal"));
    }

    #[test]
    fn accepted_stream_is_reset_to_blocking() {
        use std::io::Read as _;
        use std::net::TcpStream;
        use std::time::Instant;

        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        listener.set_nonblocking(true).unwrap();
        let addr = listener.local_addr().unwrap();
        let _client = TcpStream::connect(addr).unwrap();
        let (stream, _) = listener.accept().unwrap();

        let mut stream = stream;
        configure_connection(&stream, Duration::from_millis(200)).unwrap();

        let started = Instant::now();
        let mut buf = [0u8; 1];
        let err = stream.read(&mut buf).unwrap_err();
        assert!(matches!(
            err.kind(),
            io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
        ));
        assert!(started.elapsed() >= Duration::from_millis(100));
    }

    #[test]
    fn settling_a_page_after_sleep_keeps_only_time_before_pause() {
        let mut manager = WebManager::new();
        let mut db = Db::open_in_memory().unwrap();
        let config = Config::default();
        let (out, replies) = mpsc::channel();
        manager.set_active(true, 100);
        manager.handle_inbound(WebInbound::Connected { conn_id: 1, out }, &mut db, &config, 100);
        manager.handle_hello(1, "", "Firefox".into(), &config);
        manager.set_active(false, 120);

        let before = web::WebEventDraft {
            event_id: Some("before-pause".into()),
            url: "https://example.com/".into(),
            title: String::new(),
            start_ts: 110,
            duration: 12,
            browser: String::new(),
            source: "extension".into(),
        };
        let after = web::WebEventDraft {
            event_id: Some("after-pause".into()),
            start_ts: 120,
            ..before.clone()
        };
        manager.handle_events(1, &[before, after], &mut db, &config, 135);
        assert_eq!(manager.pending[0].span.browser, "Firefox");
        manager.flush_now(&mut db, 135);
        assert_eq!(manager.status().data_revision, 1);
        let summary = web::summary(db.conn(), echo_core::model::TimeRange::new(100, 135), &[]).unwrap();
        assert_eq!(summary.total_secs, 10);
        assert_eq!(summary.event_count, 1);
        let texts: Vec<_> = replies.try_iter().filter_map(|out| match out {
            WebOutbound::Text(text) => Some(text),
            WebOutbound::Close => None,
        }).collect();
        assert!(texts.iter().any(|text| text.contains("after-pause") && text.contains("\"discarded\":true")));
        assert!(texts.iter().any(|text| text.contains("before-pause") && text.contains("\"discarded\":false")));
    }
}

//! Event sink: ghi moi `Event` thanh mot dong JSONL vao `<dir>/<server>.jsonl`.
//!
//! Hoan toan bat dong bo: caller chi `try_send` vao channel, khong bao gio block hay panic.
//! DUNG mot OS thread la writer duy nhat (khong can tokio runtime, khong Mutex quanh file).
//! Hang doi day -> drop event + dem `dropped`; loi IO -> warn (toi da 1 lan/60s), drop event,
//! lan sau thu mo lai. Xoay vong file: khi file hien tai vuot `max_bytes` -> rename thanh `.1`.

use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::Event;

const WARN_EVERY_MS: u64 = 60_000;
const DEFAULT_MAX_BYTES: u64 = 50 * 1024 * 1024;
const DEFAULT_QUEUE: usize = 1000;
const DEFAULT_FLUSH_EVERY: Duration = Duration::from_secs(1);
const ENV_DIR: &str = "MCP_EVENT_LOG_DIR";

/// Cau hinh sink file.
#[derive(Clone, Debug)]
pub struct Config {
    /// Thu muc chua `<server>.jsonl`; tao neu chua co.
    pub dir: PathBuf,
    /// Ten server da sanitize, dung lam ten file.
    pub server: String,
    /// Nguong xoay vong: file hien tai vuot nguong -> rename thanh `<file>.1`.
    pub max_bytes: u64,
    /// Dung luong hang doi giua caller va writer thread.
    pub queue: usize,
    /// Flush khi hang doi trong hoac sau moi khoang nay.
    pub flush_every: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            dir: PathBuf::new(),
            server: String::new(),
            max_bytes: DEFAULT_MAX_BYTES,
            queue: DEFAULT_QUEUE,
            flush_every: DEFAULT_FLUSH_EVERY,
        }
    }
}

/// Doc env that: chi bat khi `MCP_EVENT_LOG_DIR` co va khong rong.
pub fn config_from_env(server: &str) -> Option<Config> {
    config_from_vars(|key| std::env::var(key).ok(), server)
}

/// Ban dung cho test: nhan map thay vi env that (giong `KitConfig::from_vars`).
pub fn config_from_vars(get: impl Fn(&str) -> Option<String>, server: &str) -> Option<Config> {
    let Some(dir) = nonempty(get(ENV_DIR)) else {
        tracing::info!("event file sink disabled: MCP_EVENT_LOG_DIR missing or empty");
        return None;
    };
    Some(Config {
        dir: PathBuf::from(dir),
        server: sanitize(server),
        ..Config::default()
    })
}

fn nonempty(value: Option<String>) -> Option<String> {
    value.map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

/// Ten file an toan: chi giu `[a-z0-9_-]`, ky tu khac (ke ca `/`, `.`, khoang trang) -> `-`.
fn sanitize(server: &str) -> String {
    let name: String = server
        .trim()
        .to_ascii_lowercase()
        .chars()
        .map(|c| match c {
            'a'..='z' | '0'..='9' | '-' | '_' => c,
            _ => '-',
        })
        .collect();
    if name.is_empty() {
        return "unknown".to_owned();
    }
    name
}

/// Khoi dong sink: spawn DUNG mot writer thread va tra ve handle de `send`.
/// Khong tu cai global; dung [`install`] cho viec do.
pub fn start(cfg: Config) -> Sink {
    Sink::start(cfg)
}

/// Handle gui event vao sink file.
pub struct Sink {
    tx: SyncSender<Event>,
    dropped: Arc<AtomicU64>,
    last_warn_ms: Arc<AtomicU64>,
}

impl Sink {
    /// Spawn writer thread. Khong can tokio runtime.
    pub fn start(cfg: Config) -> Self {
        let (tx, rx) = sync_channel(cfg.queue.max(1));
        let spawned = std::thread::Builder::new()
            .name("event-file".to_owned())
            .spawn(move || run(&cfg, &rx));
        if spawned.is_err() {
            tracing::warn!("event file sink: writer thread spawn failed, events will be dropped");
        }
        Self {
            tx,
            dropped: Arc::new(AtomicU64::new(0)),
            last_warn_ms: Arc::new(AtomicU64::new(0)),
        }
    }

    /// Khong block: hang doi day hoac writer da chet -> drop event, dem vao `dropped`.
    pub fn send(&self, ev: Event) {
        if self.tx.try_send(ev).is_err() {
            let count = self.dropped.fetch_add(1, Ordering::Relaxed) + 1;
            warn_dropped(&self.last_warn_ms, count);
        }
    }

    /// So event da bi drop vi hang doi day.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }
}

static GLOBAL: OnceLock<Sink> = OnceLock::new();

/// Cai sink toan cuc; goi lan hai bi bo qua.
pub fn install(sink: Sink) {
    let _ = GLOBAL.set(sink);
}

/// Sink da duoc `install` chua.
pub fn enabled() -> bool {
    GLOBAL.get().is_some()
}

/// Gui event qua sink toan cuc; no-op khi chua `install`.
pub fn emit(ev: Event) {
    if let Some(sink) = GLOBAL.get() {
        sink.send(ev);
    }
}

/// `config_from_env` -> `Sink::start` -> `install`.
pub fn init_from_env(server: &str) {
    if let Some(cfg) = config_from_env(server) {
        install(Sink::start(cfg));
    }
}

// shortcut: mot file/ten server, gia dinh moi server chay 1 container; scale >1 replica thi them hostname vao ten file.
fn run(cfg: &Config, rx: &Receiver<Event>) {
    if let Err(e) = std::fs::create_dir_all(&cfg.dir) {
        tracing::warn!(
            dir = %cfg.dir.display(),
            error = %e,
            "event file sink disabled: cannot create dir"
        );
        return;
    }
    let mut writer = Writer::new(cfg.dir.join(format!("{}.jsonl", cfg.server)), cfg.max_bytes);
    let flush_every = cfg.flush_every.max(Duration::from_millis(1));
    let mut last_flush = Instant::now();
    loop {
        match rx.recv_timeout(flush_every) {
            Ok(ev) => writer.write(&ev),
            Err(RecvTimeoutError::Timeout) => writer.flush(),
            Err(RecvTimeoutError::Disconnected) => {
                writer.flush();
                return;
            }
        }
        if last_flush.elapsed() >= flush_every {
            writer.flush();
            last_flush = Instant::now();
        }
    }
}

/// Trang thai writer thread (chi mot thread cham, khong can dong bo).
struct Writer {
    path: PathBuf,
    rotated: PathBuf,
    max_bytes: u64,
    out: Option<BufWriter<File>>,
    size: u64,
    last_warn_ms: u64,
}

impl Writer {
    fn new(path: PathBuf, max_bytes: u64) -> Self {
        let mut rotated = path.as_os_str().to_owned();
        rotated.push(".1");
        let mut writer = Self {
            path,
            rotated: PathBuf::from(rotated),
            max_bytes,
            out: None,
            size: 0,
            last_warn_ms: 0,
        };
        writer.reopen();
        writer
    }

    fn reopen(&mut self) {
        match OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
        {
            Ok(file) => {
                self.size = file.metadata().map_or(0, |m| m.len());
                self.out = Some(BufWriter::new(file));
            }
            Err(e) => {
                self.out = None;
                self.warn("open", &e);
            }
        }
    }

    fn write(&mut self, ev: &Event) {
        let line = match serde_json::to_string(ev) {
            Ok(json) => json + "\n",
            Err(e) => {
                tracing::warn!(error = %e, "event file sink: serialize failed, event dropped");
                return;
            }
        };
        let bytes = u64::try_from(line.len()).unwrap_or(u64::MAX);
        if self.size > 0 && self.size + bytes > self.max_bytes {
            self.rotate();
        }
        if self.out.is_none() {
            self.reopen();
        }
        let error = match self.out.as_mut() {
            Some(out) => out.write_all(line.as_bytes()).err(),
            None => return,
        };
        if let Some(e) = error {
            self.warn("write", &e);
            self.out = None;
            return;
        }
        self.size += bytes;
    }

    /// Xoay vong: flush + dong file, rename `<file>` -> `<file>.1` (ghi de ban cu), mo file moi.
    /// Rename loi -> van ghi tiep file hien tai (chi warn), khong mat du lieu.
    fn rotate(&mut self) {
        self.flush();
        self.out = None;
        match std::fs::rename(&self.path, &self.rotated) {
            Ok(()) => self.reopen(),
            Err(e) => self.warn("rotate", &e),
        }
    }

    fn flush(&mut self) {
        let error = match self.out.as_mut() {
            Some(out) => out.flush().err(),
            None => return,
        };
        if let Some(e) = error {
            self.warn("flush", &e);
            self.out = None;
        }
    }

    /// Canh bao toi da mot lan / 60s de khong spam log khi dia loi.
    fn warn(&mut self, action: &str, error: &std::io::Error) {
        let now = now_ms();
        if now.saturating_sub(self.last_warn_ms) < WARN_EVERY_MS {
            return;
        }
        self.last_warn_ms = now;
        tracing::warn!(
            path = %self.path.display(),
            action,
            error = %error,
            "event file sink io error"
        );
    }
}

fn now_ms() -> u64 {
    let ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    u64::try_from(ms).unwrap_or(u64::MAX)
}

/// Canh bao toi da mot lan / 60s khi hang doi day.
fn warn_dropped(last_warn_ms: &AtomicU64, dropped: u64) {
    let now = now_ms();
    let last = last_warn_ms.load(Ordering::Relaxed);
    if now.saturating_sub(last) < WARN_EVERY_MS {
        return;
    }
    if last_warn_ms
        .compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed)
        .is_ok()
    {
        tracing::warn!(dropped, "event file queue full, event dropped");
    }
}

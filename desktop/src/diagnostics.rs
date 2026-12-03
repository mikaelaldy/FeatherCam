use crate::config::Config;
use serde_json::{Map, Value, json};
use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, SyncSender},
    },
    time::{SystemTime, UNIX_EPOCH},
};
use tracing::{
    Event, Metadata, Subscriber,
    field::{Field, Visit},
    span::{Attributes, Id, Record},
};

const RECENT_EVENTS: usize = 160;
const MAX_FIELD_CHARS: usize = 1024;
const MAX_LOG_BYTES: u64 = 512 * 1024;
static LOG: OnceLock<Arc<Diagnostics>> = OnceLock::new();

struct Diagnostics {
    recent: Mutex<Recent>,
    path: Option<PathBuf>,
    file_error: Mutex<Option<String>>,
}

pub fn init() {
    let path = Config::path().map(|path| path.with_file_name("logs").join("feathercam.log"));
    let state = Arc::new(Diagnostics {
        recent: Mutex::new(Recent::default()),
        path,
        file_error: Mutex::new(None),
    });
    let file = state
        .path
        .as_ref()
        .and_then(|path| match RotatingFile::open(path.clone()) {
            Ok(file) => Some(file),
            Err(error) => {
                *state.file_error.lock().unwrap() = Some(error.to_string());
                None
            }
        })
        .and_then(|mut file| {
            let (send, receive) = mpsc::sync_channel::<Arc<str>>(RECENT_EVENTS);
            let log = Arc::clone(&state);
            match std::thread::Builder::new()
                .name("feathercam-log".into())
                .spawn(move || {
                    for line in receive {
                        if let Err(error) = file.write(&line) {
                            *log.file_error.lock().unwrap() = Some(error.to_string());
                            break;
                        }
                    }
                }) {
                Ok(_) => Some(send),
                Err(error) => {
                    *state.file_error.lock().unwrap() = Some(error.to_string());
                    None
                }
            }
        });
    if tracing::subscriber::set_global_default(Events {
        state: Arc::clone(&state),
        file,
        next_span: AtomicU64::new(1),
    })
    .is_ok()
    {
        let _ = LOG.set(state);
        tracing::info!(version = env!("CARGO_PKG_VERSION"), "FeatherCam started");
    }
}

pub fn report() -> String {
    let Some(log) = LOG.get() else {
        return "No events recorded.".into();
    };
    let path = log
        .path
        .as_ref()
        .map_or_else(|| "Unavailable".into(), |path| path.display().to_string());
    let error = log.file_error.lock().unwrap().clone();
    let events: Vec<_> = log.recent.lock().unwrap().lines.iter().cloned().collect();
    let mut report = format!("Log file  {path}\n");
    if let Some(error) = error {
        report.push_str(&format!("Log file error  {error}\n"));
    }
    report.push_str("\nRecent events (UTC Unix milliseconds)\n");
    for event in events {
        report.push_str(&event);
        report.push('\n');
    }
    report
}

#[derive(Default)]
struct Recent {
    lines: VecDeque<Arc<str>>,
}

impl Recent {
    fn push(&mut self, line: Arc<str>) {
        if self.lines.len() == RECENT_EVENTS {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }
}

struct RotatingFile {
    path: PathBuf,
    file: Option<File>,
    bytes: u64,
}

impl RotatingFile {
    fn open(path: PathBuf) -> io::Result<Self> {
        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory)?;
        }
        let file = OpenOptions::new().append(true).create(true).open(&path)?;
        let bytes = file.metadata()?.len();
        Ok(Self {
            path,
            file: Some(file),
            bytes,
        })
    }

    fn write(&mut self, line: &str) -> io::Result<()> {
        let len = line.len() as u64 + 1;
        if len > MAX_LOG_BYTES {
            return Ok(());
        }
        if self.bytes + len > MAX_LOG_BYTES {
            drop(self.file.take());
            fs::rename(&self.path, self.path.with_extension("log.1"))?;
            self.file = Some(File::create(&self.path)?);
            self.bytes = 0;
        }
        let file = self
            .file
            .as_mut()
            .ok_or_else(|| io::Error::other("Log file is closed"))?;
        writeln!(file, "{line}")?;
        self.bytes += len;
        Ok(())
    }
}

struct Events {
    state: Arc<Diagnostics>,
    file: Option<SyncSender<Arc<str>>>,
    next_span: AtomicU64,
}

// Record structured events. FeatherCam has no span-based instrumentation.
impl Subscriber for Events {
    fn enabled(&self, meta: &Metadata<'_>) -> bool {
        meta.is_event() && meta.target().starts_with("feathercam")
    }
    fn new_span(&self, _: &Attributes<'_>) -> Id {
        Id::from_u64(self.next_span.fetch_add(1, Ordering::Relaxed))
    }
    fn record(&self, _: &Id, _: &Record<'_>) {}
    fn record_follows_from(&self, _: &Id, _: &Id) {}
    fn enter(&self, _: &Id) {}
    fn exit(&self, _: &Id) {}

    fn event(&self, event: &Event<'_>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default();
        let line: Arc<str> = json!({
            "timestamp_ms": time.as_millis() as u64,
            "level": event.metadata().level().as_str(),
            "target": event.metadata().target(),
            "fields": fields.0,
        })
        .to_string()
        .into();
        self.state.recent.lock().unwrap().push(Arc::clone(&line));
        if let Some(file) = &self.file {
            let _ = file.try_send(line);
        }
    }
}

#[derive(Default)]
struct Fields(Map<String, Value>);

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.0.insert(
            field.name().into(),
            Value::String(value.chars().take(MAX_FIELD_CHARS).collect()),
        );
    }
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.record_str(field, &format!("{value:?}"));
    }
    fn record_u64(&mut self, field: &Field, value: u64) {
        self.0.insert(field.name().into(), value.into());
    }
    fn record_i64(&mut self, field: &Field, value: i64) {
        self.0.insert(field.name().into(), value.into());
    }
    fn record_bool(&mut self, field: &Field, value: bool) {
        self.0.insert(field.name().into(), value.into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_only_the_most_recent_events_in_order() {
        let mut recent = Recent::default();
        for i in 0..RECENT_EVENTS + 2 {
            recent.push(i.to_string().into());
        }
        assert_eq!(recent.lines.len(), RECENT_EVENTS);
        assert_eq!(&**recent.lines.front().unwrap(), "2");
        assert_eq!(
            &**recent.lines.back().unwrap(),
            (RECENT_EVENTS + 1).to_string()
        );
    }

    #[test]
    fn subscriber_records_timestamp_and_structured_fields() {
        let state = Arc::new(Diagnostics {
            recent: Mutex::new(Recent::default()),
            path: None,
            file_error: Mutex::new(None),
        });
        tracing::subscriber::with_default(
            Events {
                state: Arc::clone(&state),
                file: None,
                next_span: AtomicU64::new(1),
            },
            || tracing::info!(port = 49152u64, ready = true, "USB forward ready"),
        );
        let log = state.recent.lock().unwrap();
        let event: Value = serde_json::from_str(log.lines.back().unwrap()).unwrap();
        assert!(event["timestamp_ms"].as_u64().unwrap() > 0);
        assert_eq!(event["fields"]["port"], 49152);
        assert_eq!(event["fields"]["ready"], true);
        assert_eq!(event["fields"]["message"], "USB forward ready");
    }

    #[test]
    fn rotates_current_log_with_one_backup() {
        let directory =
            std::env::temp_dir().join(format!("feathercam-log-test-{}", std::process::id()));
        let path = directory.join("feathercam.log");
        let mut log = RotatingFile::open(path.clone()).unwrap();
        let full = "x".repeat(MAX_LOG_BYTES as usize - 1);
        for _ in 0..2 {
            log.write(&full).unwrap();
            log.write("latest").unwrap();
        }
        drop(log);
        assert_eq!(fs::read_to_string(&path).unwrap(), "latest\n");
        assert_eq!(
            fs::metadata(path.with_extension("log.1")).unwrap().len(),
            MAX_LOG_BYTES
        );
        fs::remove_dir_all(directory).unwrap();
    }
}

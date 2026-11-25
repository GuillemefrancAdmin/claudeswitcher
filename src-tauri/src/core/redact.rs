//! Logging with secret redaction (design D8). Every configured secret is
//! replaced by `****` before a line reaches the sink.

use std::io::Write;
use std::sync::{Mutex, RwLock};

const MASK: &str = "****";

/// Replace every occurrence of each secret in `text`. Secrets shorter than 4
/// characters are ignored to avoid masking ordinary words.
pub fn redact(text: &str, secrets: &[String]) -> String {
    let mut out = text.to_owned();
    for s in secrets.iter().filter(|s| s.len() >= 4) {
        out = out.replace(s.as_str(), MASK);
    }
    out
}

pub struct RedactingLogger {
    secrets: RwLock<Vec<String>>,
    sink: Mutex<Box<dyn Write + Send>>,
    level: log::LevelFilter,
}

impl RedactingLogger {
    pub fn new(sink: Box<dyn Write + Send>, level: log::LevelFilter) -> Self {
        Self { secrets: RwLock::new(Vec::new()), sink: Mutex::new(sink), level }
    }

    /// Replace the set of secrets to mask (called whenever the profile key
    /// changes).
    pub fn set_secrets(&self, secrets: Vec<String>) {
        *self.secrets.write().unwrap() = secrets;
    }

    fn format(&self, record: &log::Record) -> String {
        let line = format!(
            "{} {:<5} {}: {}",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
            record.level(),
            record.target(),
            record.args()
        );
        redact(&line, &self.secrets.read().unwrap())
    }
}

impl log::Log for RedactingLogger {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= self.level
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let line = self.format(record);
        if let Ok(mut sink) = self.sink.lock() {
            let _ = writeln!(sink, "{line}");
            let _ = sink.flush();
        }
    }

    fn flush(&self) {
        if let Ok(mut sink) = self.sink.lock() {
            let _ = sink.flush();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use log::Log;
    use std::sync::Arc;

    #[derive(Clone, Default)]
    struct Buf(Arc<Mutex<Vec<u8>>>);
    impl Write for Buf {
        fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(b);
            Ok(b.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn logged_key_is_masked() {
        let buf = Buf::default();
        let logger = RedactingLogger::new(Box::new(buf.clone()), log::LevelFilter::Info);
        logger.set_secrets(vec!["sk-litellm-123456".into()]);

        logger.log(
            &log::Record::builder()
                .level(log::Level::Info)
                .target("test")
                .args(format_args!("calling gateway with key sk-litellm-123456 twice sk-litellm-123456"))
                .build(),
        );

        let out = String::from_utf8(buf.0.lock().unwrap().clone()).unwrap();
        assert!(!out.contains("sk-litellm-123456"), "{out}");
        assert_eq!(out.matches("****").count(), 2, "{out}");
    }

    #[test]
    fn short_secrets_ignored() {
        assert_eq!(redact("a b c", &["b".into()]), "a b c");
    }
}

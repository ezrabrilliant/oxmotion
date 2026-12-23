use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use oxmotion_core::{LogLevel, LogMessage};

/// The most messages kept between two calls of `take`. An endless loop that logs would
/// otherwise fill the memory before its time is up.
const MAX_MESSAGES: usize = 1000;

/// Collects what a project prints with `console.log`, also when a frame or the loading
/// fails. Clones share their messages, so keep one to read what an engine printed.
#[derive(Debug, Clone, Default)]
pub struct Console(Arc<Mutex<Messages>>);

#[derive(Debug, Default)]
struct Messages {
    kept: Vec<LogMessage>,
    /// How many came after the limit.
    dropped: u64,
}

impl Console {
    /// The messages since the last call, in the order they were printed.
    pub fn take(&self) -> Vec<LogMessage> {
        let Messages { mut kept, dropped } = std::mem::take(&mut *self.messages());
        if dropped > 0 {
            let noun = if dropped == 1 { "message" } else { "messages" };
            kept.push(LogMessage {
                level: LogLevel::Log,
                frame: kept.last().and_then(|last| last.frame),
                source: None,
                text: format!("… and {dropped} more {noun}"),
            });
        }
        kept
    }

    pub(crate) fn add(&self, message: LogMessage) {
        let mut messages = self.messages();
        if messages.kept.len() < MAX_MESSAGES {
            messages.kept.push(message);
        } else {
            messages.dropped += 1;
        }
    }

    fn messages(&self) -> MutexGuard<'_, Messages> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

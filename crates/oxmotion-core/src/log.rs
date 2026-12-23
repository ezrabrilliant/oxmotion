use std::fmt;

use crate::SourceLocation;

/// What a project's JS printed with `console.log` or one of its relatives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogMessage {
    pub level: LogLevel,
    /// The frame that was being rendered; `None` while the project loads.
    pub frame: Option<u32>,
    /// Where `console.log` was called. If the call goes over several lines, it can be a line
    /// inside its arguments.
    pub source: Option<SourceLocation>,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogLevel {
    /// `console.log` and the others that only print something, such as `console.info`.
    Log,
    Warn,
    Error,
}

/// `[log] src/Intro.tsx:12:3: frame 45: hello`. The brackets tell it from oxmotion's own
/// warnings and errors.
impl fmt::Display for LogMessage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self.level {
            LogLevel::Log => "[log] ",
            LogLevel::Warn => "[warn] ",
            LogLevel::Error => "[error] ",
        })?;
        if let Some(source) = &self.source {
            write!(f, "{source}: ")?;
        }
        if let Some(frame) = self.frame {
            write!(f, "frame {frame}: ")?;
        }
        f.write_str(&self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shows_the_place_and_the_frame_when_they_are_known() {
        let mut message = LogMessage {
            level: LogLevel::Log,
            frame: Some(45),
            source: Some(SourceLocation {
                file: "src/Intro.tsx".into(),
                line: 12,
                column: 3,
            }),
            text: "hello".into(),
        };
        assert_eq!(
            message.to_string(),
            "[log] src/Intro.tsx:12:3: frame 45: hello"
        );
        message.frame = None;
        message.level = LogLevel::Warn;
        assert_eq!(message.to_string(), "[warn] src/Intro.tsx:12:3: hello");
        message.source = None;
        message.level = LogLevel::Error;
        assert_eq!(message.to_string(), "[error] hello");
    }
}

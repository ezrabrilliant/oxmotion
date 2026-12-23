use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, BufReader};
use std::path::Path;
use std::process::{ChildStderr, ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use process_wrap::std::{ChildWrapper, CommandWrap};
#[cfg(windows)]
use process_wrap::std::{JobObject, KillOnDrop};

use crate::Ffmpeg;

/// How many lines of FFmpeg's messages an error shows.
const LAST_LINES: usize = 20;

/// How often `wait` checks whether FFmpeg has stopped, and whether it was cancelled.
const POLL: Duration = Duration::from_millis(5);

/// Why FFmpeg didn't do its work.
#[derive(Debug, thiserror::Error)]
pub enum ProcessError {
    #[error("can't run ffmpeg: {0}")]
    Start(io::Error),

    #[error("can't wait for ffmpeg: {0}")]
    Wait(io::Error),

    #[error("cancelled")]
    Cancelled,

    #[error("ffmpeg stopped with {status}. The last lines it printed:\n{messages}")]
    Failed {
        status: ExitStatus,
        messages: String,
    },
}

impl ProcessError {
    /// What FFmpeg said first, which is what went wrong. The rest is what doesn't work because
    /// of it. If something else stopped it, it said nothing.
    pub fn reason(&self) -> Option<String> {
        let ProcessError::Failed { messages, status } = self else {
            return None;
        };
        let Some(first) = messages.lines().next() else {
            return Some(format!("ffmpeg stopped with {status}"));
        };
        // `[in#0 @ 000001b43fb85840] Error opening input: …`
        let reason = first.split_once("] ").map_or(first, |(_, text)| text);
        Some(reason.to_string())
    }

    /// Whether the file has no stream of the kind that `-map` asks for.
    pub fn is_no_stream(&self) -> bool {
        matches!(self, ProcessError::Failed { messages, .. } if messages.contains("matches no streams"))
    }
}

/// An FFmpeg that runs. Dropping it stops it.
pub struct Process {
    child: Box<dyn ChildWrapper>,
    /// Collects the last lines that FFmpeg prints.
    messages: Option<JoinHandle<VecDeque<String>>>,
}

impl Ffmpeg {
    /// Runs FFmpeg with these arguments, after those that make it print nothing but errors.
    pub fn start<A: AsRef<OsStr>>(
        &self,
        arguments: impl IntoIterator<Item = A>,
        stdin: Stdio,
        stdout: Stdio,
    ) -> Result<Process, ProcessError> {
        self.run("error", arguments, stdin, stdout, last_lines)
    }

    /// Like `start`, but FFmpeg also says what it does, and `each` gets every line of that. It
    /// runs on a thread of its own.
    pub fn start_talking<A: AsRef<OsStr>>(
        &self,
        arguments: impl IntoIterator<Item = A>,
        stdin: Stdio,
        stdout: Stdio,
        mut each: impl FnMut(&str) + Send + 'static,
    ) -> Result<Process, ProcessError> {
        // With their level, errors can be told from the rest. `repeat` keeps FFmpeg from
        // counting lines that are the same.
        self.run(
            "repeat+level+info",
            arguments,
            stdin,
            stdout,
            move |output| {
                let errors = lines(output).filter_map(|line| {
                    each(&line);
                    error(&line)
                });
                last(errors)
            },
        )
    }

    fn run<A: AsRef<OsStr>>(
        &self,
        level: &str,
        arguments: impl IntoIterator<Item = A>,
        stdin: Stdio,
        stdout: Stdio,
        read: impl FnOnce(BufReader<ChildStderr>) -> VecDeque<String> + Send + 'static,
    ) -> Result<Process, ProcessError> {
        let mut command = self.command();
        command
            .args(["-hide_banner", "-nostats", "-loglevel", level])
            .args(arguments)
            .stdin(stdin)
            .stdout(stdout)
            .stderr(Stdio::piped());
        let mut child = spawn(command).map_err(ProcessError::Start)?;
        let messages = child
            .stderr()
            .take()
            .map(|stderr| std::thread::spawn(move || read(BufReader::new(stderr))));
        Ok(Process { child, messages })
    }
}

impl Process {
    /// What FFmpeg reads. `None` if it isn't a pipe, or was taken before.
    pub fn take_stdin(&mut self) -> Option<ChildStdin> {
        self.child.stdin().take()
    }

    /// What FFmpeg writes. `None` if it isn't a pipe, or was taken before.
    pub fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.child.stdout().take()
    }

    /// Waits until FFmpeg has done its work. With `cancelled`, it stops waiting as soon as the
    /// flag is set. FFmpeg may wait for its input, so close that first.
    pub fn wait(&mut self, cancelled: Option<&AtomicBool>) -> Result<(), ProcessError> {
        let status = loop {
            if let Some(status) = self.child.try_wait().map_err(ProcessError::Wait)? {
                break status;
            }
            if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
                return Err(ProcessError::Cancelled);
            }
            std::thread::sleep(POLL);
        };
        if status.success() {
            return Ok(());
        }
        let messages = self.messages.take().and_then(|thread| thread.join().ok());
        let lines: Vec<String> = messages.unwrap_or_default().into();
        Err(ProcessError::Failed {
            status,
            messages: lines.join("\n"),
        })
    }

    /// Waits like `wait`, and returns the last lines that FFmpeg has printed. That can be errors
    /// although it could do its work.
    pub fn errors(mut self) -> Result<Vec<String>, ProcessError> {
        self.wait(None)?;
        let messages = self.messages.take().and_then(|thread| thread.join().ok());
        Ok(messages.unwrap_or_default().into())
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // `kill` goes by the process id, which another program may have once FFmpeg has ended.
        if !matches!(self.child.try_wait(), Ok(Some(_))) {
            let _ = self.child.kill();
        }
        let _ = self.child.wait();
    }
}

/// The name of a file for FFmpeg. The prefix stops it from reading a relative name as an option
/// or as a protocol such as `take:`.
pub fn file_argument(path: &Path) -> OsString {
    let mut argument = OsString::from("file:");
    argument.push(path.as_os_str());
    argument
}

fn lines(output: impl BufRead) -> impl Iterator<Item = String> {
    let lines = output.split(b'\n').map_while(Result::ok);
    lines.map(|line| String::from_utf8_lossy(&line).trim_end().to_string())
}

fn last_lines(output: impl BufRead) -> VecDeque<String> {
    last(lines(output))
}

fn last(lines: impl Iterator<Item = String>) -> VecDeque<String> {
    let mut last = VecDeque::with_capacity(LAST_LINES);
    for line in lines {
        if last.len() == LAST_LINES {
            last.pop_front();
        }
        last.push_back(line);
    }
    last
}

/// A line that has its level, as it would be without that, if it is an error.
fn error(line: &str) -> Option<String> {
    let levels = ["[error] ", "[fatal] ", "[panic] "];
    let level = levels.into_iter().find(|level| line.contains(level))?;
    Some(line.replacen(level, "", 1))
}

/// Starts FFmpeg. On Windows, `ffmpeg.exe` may be a small program that only starts the real
/// one, for example when Chocolatey installed it. Killing just that one would leave the real
/// FFmpeg running, with the unfinished video open. So there, all programs that it starts
/// belong to a job, and `kill` stops the whole job. If oxmotion itself is killed, so is the
/// job.
fn spawn(command: Command) -> io::Result<Box<dyn ChildWrapper>> {
    let mut command = CommandWrap::from(command);
    #[cfg(windows)]
    command.wrap(JobObject).wrap(KillOnDrop);
    command.spawn()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_told_from_the_rest() {
        let context = "[in#0 @ 000001b43fb85840] ";
        assert_eq!(
            error(&format!("{context}[error] Error opening input")),
            Some(format!("{context}Error opening input"))
        );
        assert_eq!(error("[fatal] Stream map").as_deref(), Some("Stream map"));
        assert_eq!(error("[info]   Duration: 00:00:03.00"), None);
    }

    #[test]
    fn only_the_last_lines_are_kept() {
        let text: String = (0..50).map(|i| format!("line {i}\r\n")).collect();
        let lines = last_lines(text.as_bytes());
        assert_eq!(lines.len(), LAST_LINES);
        assert_eq!(
            (lines[0].as_str(), lines[19].as_str()),
            ("line 30", "line 49")
        );
    }
}

use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::io::{self, BufRead, BufReader};
use std::path::Path;
use std::process::{ChildStdin, ChildStdout, Command, ExitStatus, Stdio};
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
        let mut command = self.command();
        command
            .args(["-hide_banner", "-loglevel", "error"])
            .args(arguments)
            .stdin(stdin)
            .stdout(stdout)
            .stderr(Stdio::piped());
        let mut child = spawn(command).map_err(ProcessError::Start)?;
        let messages = child
            .stderr()
            .take()
            .map(|stderr| std::thread::spawn(move || last_lines(BufReader::new(stderr))));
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

fn last_lines(output: impl BufRead) -> VecDeque<String> {
    let mut last = VecDeque::with_capacity(LAST_LINES);
    for line in output.split(b'\n').map_while(Result::ok) {
        if last.len() == LAST_LINES {
            last.pop_front();
        }
        let line = String::from_utf8_lossy(&line);
        last.push_back(line.trim_end().to_string());
    }
    last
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

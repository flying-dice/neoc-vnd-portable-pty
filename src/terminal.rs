//! A live terminal: the pseudo-terminal, the process on it, and the two threads that do its blocking waits.
//!
//! The crate's reader and child are blocking: a read returns when the process writes, a wait when the process ends.
//! Neither can be interrupted from outside. So each has a thread of its own, and nothing the script or the engine does
//! ever waits for one of those threads (only for what they publish):
//!
//! - the **reader** fills a bounded buffer ([`Output`]) and stops when the terminal's other end is closed (every
//!   process that held it is gone), when reading fails, or when the terminal is closed;
//! - the **child's** thread owns the process: it sees it end, and it is the only one that signals it.
//!
//! A write is made on the calling thread, which waits until the process has room for the bytes (a native module cannot
//! yield, so a script that waits is the whole script: see the README). The reader drains the process's output into the
//! buffer meanwhile, up to 256 KiB.
//!
//! **Closing** ([`Terminal::close`]: `close()`) never blocks. It tells the child's thread to end the process and
//! closes the buffer, which ends every `read` and frees a reader that was waiting for room. The writer and the
//! terminal's own descriptor are let go of on a short thread of their own: the crate's writer says "end of input" to
//! the process when it is dropped, a write that waits while the process's input is full, and that must not hold up
//! the caller. The threads end by themselves: the child's once the process is gone (a quarter of a second later at
//! most, the crate's grace between the hangup and the kill), the reader once the terminal's other end is closed,
//! which the process's end does. A process that outlives its parent and keeps the terminal open (one started with
//! `nohup`, say) keeps the reader in its read until it ends too: that costs a parked thread and a descriptor.
//!
//! **Dropping** the last owner (the handle collected, the state closing with the process) does close, and then waits,
//! for at most [`REAP`], until the process has been ended and reaped (the hangup, the grace, the kill, the wait), so
//! that a process that ignores the hangup is gone before the engine goes on, or exits. The wait is bounded: a
//! process the system cannot end (stuck in the kernel) is left to it. Only the process this terminal started is
//! signalled, and only before it is reaped.

use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use parking_lot::{Condvar, Mutex};
use pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};

use crate::api::{ExitStatus, PtyError};
use crate::options::{Command, existing_dir};
use crate::stream::{Chunk, History, Output, READ_CHUNK};

/// How long the child's thread sleeps between two looks at a process that gave no sign of ending. The end of the
/// output wakes it at once (see [`Signal::Look`]), so this is only how late `wait()` learns of a process that ended
/// while another one still holds its terminal.
const POLL: Duration = Duration::from_millis(100);

/// The first sleep after a sign that the process is ending; it doubles up to [`POLL`].
const POLL_SOON: Duration = Duration::from_millis(1);

/// The most the last owner's drop waits for the process to be ended and reaped: the crate's hangup grace is a quarter
/// of a second, so this is for a busy machine.
const REAP: Duration = Duration::from_secs(5);

/// The stack of each thread: they hold a small buffer and call the operating system.
const THREAD_STACK: usize = 128 * 1024;

/// What the child's thread is told.
enum Signal {
    /// End the process.
    Kill,
    /// The process may have ended (its output did): look now, not at the next [`POLL`].
    Look,
}

/// How the process ended, or why that is not known.
#[derive(Clone)]
enum Ended {
    Status(ExitStatus),
    /// The operating system did not say how it ended.
    Failed(String),
    /// The thread that watched the process stopped without saying.
    Lost,
}

impl Ended {
    fn into_result(self) -> Result<ExitStatus, PtyError> {
        match self {
            Self::Status(status) => Ok(status),
            Self::Failed(reason) => Err(PtyError::Io { reason }),
            Self::Lost => Err(PtyError::Other {
                reason: "the thread that watched the process stopped without saying how it ended"
                    .to_owned(),
            }),
        }
    }
}

/// Where the child's thread says how the process ended, and `wait` waits for it.
struct Exit {
    ended: Mutex<Option<Ended>>,
    said: Condvar,
}

impl Exit {
    fn new() -> Self {
        Self {
            ended: Mutex::new(None),
            said: Condvar::new(),
        }
    }

    fn say(&self, ended: Ended) {
        *self.ended.lock() = Some(ended);
        self.said.notify_all();
    }

    fn get(&self) -> Option<Ended> {
        self.ended.lock().clone()
    }

    /// Wait for what was said, for `limit` at most; whether it was said.
    fn wait_for(&self, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        let mut ended = self.ended.lock();
        while ended.is_none() {
            if self.said.wait_until(&mut ended, deadline).timed_out() {
                return ended.is_some();
            }
        }
        true
    }

    fn wait(&self) -> Ended {
        let mut ended = self.ended.lock();
        loop {
            if let Some(ended) = ended.clone() {
                return ended;
            }
            self.said.wait(&mut ended);
        }
    }
}

/// Said by the child's thread when it stops, whatever stopped it: a wait never waits for a thread that is gone.
struct Lost(Arc<Exit>);

impl Drop for Lost {
    fn drop(&mut self) {
        if self.0.get().is_none() {
            self.0.say(Ended::Lost);
        }
    }
}

/// The terminal's own end: resized here, let go of at close.
type Master = Mutex<Option<Box<dyn MasterPty + Send>>>;

/// The terminal a `Pty` handle holds. Dropping it closes it.
pub(crate) struct Terminal {
    output: Arc<Output>,
    /// Set for a session: the reader fills this and never waits for a `read`.
    history: Option<Arc<History>>,
    master: Master,
    /// The process's input. Dropping it says "end of input" to the process (the crate writes a newline and the
    /// terminal's end-of-file character to the terminal, which waits while the process's input is full).
    writer: Mutex<Option<Box<dyn Write + Send>>>,
    child: Mutex<mpsc::Sender<Signal>>,
    exit: Arc<Exit>,
    process_id: Option<u32>,
    closed: AtomicBool,
}

impl Terminal {
    /// Open a terminal and start `command` on it. It forks, so it may take a moment.
    pub(crate) fn spawn(command: Command) -> Result<Self, PtyError> {
        Self::start(command, false)
    }

    /// As [`Terminal::spawn`], for a session: the output is kept for polls and nothing waits for a `read`.
    pub(crate) fn spawn_session(command: Command) -> Result<Self, PtyError> {
        Self::start(command, true)
    }

    fn start(command: Command, session: bool) -> Result<Self, PtyError> {
        let size = PtySize {
            rows: command.rows,
            cols: command.cols,
            pixel_width: 0,
            pixel_height: 0,
        };
        let builder = builder(command)?;
        let pair = native_pty_system().openpty(size).map_err(not_started)?;
        let child = pair.slave.spawn_command(builder).map_err(not_started)?;
        // the process has its own copy of the terminal's other end: with ours gone, its end is the end of the output
        drop(pair.slave);
        let process_id = child.process_id();

        let (signals, signalled) = mpsc::channel();
        let exit = Arc::new(Exit::new());
        // from here on the child's thread owns the process, and ends it if the rest was not set up
        let lost = Lost(Arc::clone(&exit));
        let said = Arc::clone(&exit);
        thread("neoc-pty-child", move || {
            let _lost = lost;
            watch_child(child, &signalled, &said);
        })?;
        let history = session.then(|| Arc::new(History::new()));
        let (output, writer) = match attach(pair.master.as_ref(), &signals, history.clone()) {
            Ok(attached) => attached,
            Err(e) => {
                let _ = signals.send(Signal::Kill);
                return Err(e);
            }
        };
        Ok(Self {
            output,
            history,
            master: Mutex::new(Some(pair.master)),
            writer: Mutex::new(Some(writer)),
            child: Mutex::new(signals),
            exit,
            process_id,
            closed: AtomicBool::new(false),
        })
    }

    pub(crate) fn is_session(&self) -> bool {
        self.history.is_some()
    }

    pub(crate) fn output(&self) -> &Output {
        &self.output
    }

    /// A session's output from the absolute offset `after`, without waiting; `None` for a terminal that is not a
    /// session. Also whether the process has ended, and how.
    pub(crate) fn poll(&self, after: u64, max: usize) -> Option<(Chunk, Option<ExitStatus>)> {
        let history = self.history.as_ref()?;
        let exit = match self.exit.get() {
            Some(Ended::Status(s)) => Some(s),
            _ => None,
        };
        // over: the process ended and its output has been read to the end (so nothing more will be appended)
        let over = exit.is_some() && self.output.ended();
        let chunk = history.poll(after, max, over);
        // exited only once the caller has been given everything
        let exit = exit.filter(|_| over && chunk.next == chunk.end);
        Some((chunk, exit))
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    /// The process's id while it runs and the terminal is open: afterwards the number is the operating system's to
    /// give to another process.
    pub(crate) fn process_id(&self) -> Option<u32> {
        if self.is_closed() || self.exit.get().is_some() {
            return None;
        }
        self.process_id
    }

    pub(crate) fn resize(&self, rows: u16, cols: u16) -> Result<(), PtyError> {
        let master = self.master.lock();
        let Some(master) = master.as_ref() else {
            return Err(PtyError::Closed);
        };
        master
            .resize(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| PtyError::Io {
                reason: format!("{e:#}"),
            })
    }

    /// Ask for the process to be ended. Nothing waits here: `wait` says when it is gone.
    pub(crate) fn kill(&self) {
        // a thread that is gone has seen the process end
        let _ = self.child.lock().send(Signal::Kill);
    }

    /// Give `data` to the process as its input and wait until the terminal has taken it all.
    pub(crate) fn write(&self, data: &[u8]) -> Result<(), PtyError> {
        let mut writer = self.writer.lock();
        // the writer is let go of when the terminal is closed, so this is the closed terminal, also for no bytes
        let Some(writer) = writer.as_mut() else {
            return Err(PtyError::Closed);
        };
        if data.is_empty() {
            return Ok(());
        }
        writer
            .write_all(data)
            .and_then(|()| writer.flush())
            .map_err(|e| PtyError::Io {
                reason: e.to_string(),
            })
    }

    /// Wait for the process to end.
    pub(crate) fn wait(&self) -> Result<ExitStatus, PtyError> {
        self.exit.wait().into_result()
    }

    /// End the process and let go of the terminal. Never blocks; closing again does nothing. See the module docs.
    pub(crate) fn close(&self) {
        let Some(release) = self.begin_close() else {
            return;
        };
        self.let_go(release);
    }

    /// Let go of the writer and the terminal. A process that has ended, with every other holder of the terminal gone
    /// (the output has ended), has nobody left to take the writer's end-of-input: nothing waits, so it is done here.
    /// Otherwise the end-of-input is a write that may wait (a descendant holds the terminal open with its input full,
    /// or the process was not reaped in time): not on this thread.
    fn let_go(&self, release: Release) {
        if self.exit.get().is_some() && self.output.ended() {
            drop(release);
            return;
        }
        let release = Arc::new(Mutex::new(Some(release)));
        let handed = Arc::clone(&release);
        let started = thread("neoc-pty-close", move || drop(handed.lock().take()));
        if started.is_err() {
            // no thread to be had: the process was told to end first, so the write waits for little
            drop(release.lock().take());
        }
    }

    /// The first half of closing: the process is told to end and the output ends. What is left to let go of.
    fn begin_close(&self) -> Option<Release> {
        if self.closed.swap(true, Ordering::SeqCst) {
            return None;
        }
        self.kill();
        self.output.close();
        // taken out of the locks first: dropping the writer is a write to the terminal
        let writer = self.writer.lock().take();
        let master = self.master.lock().take();
        Some(Release {
            _writer: writer,
            _master: master,
        })
    }
}

/// The terminal's own end and the process's input, let go of when this is dropped.
struct Release {
    _writer: Option<Box<dyn Write + Send>>,
    _master: Option<Box<dyn MasterPty + Send>>,
}

impl Drop for Terminal {
    /// The last owner: close, and wait (for [`REAP`] at most) until the process has been ended and reaped, so that
    /// it cannot outlive its terminal, nor this process. Then the writer is let go of as `close` does: on this thread
    /// only when nothing can make its end-of-input wait (the process is gone and the output has ended), else on a
    /// thread of its own, so that the bound holds.
    fn drop(&mut self) {
        let release = self.begin_close();
        if self.exit.get().is_none() {
            self.exit.wait_for(REAP);
        }
        if let Some(release) = release {
            self.let_go(release);
        }
    }
}

/// The crate's error (an `anyhow` one, with its causes) as the reason a command was not started.
fn not_started(e: impl std::fmt::Display) -> PtyError {
    PtyError::Spawn {
        reason: format!("{e:#}"),
    }
}

/// The crate's error as the reason of anything else that went wrong.
fn other(e: impl std::fmt::Display) -> PtyError {
    PtyError::Other {
        reason: format!("{e:#}"),
    }
}

/// Start the reader of the terminal `master` is the near end of, and take its writer.
fn attach(
    master: &(dyn MasterPty + Send),
    signals: &mpsc::Sender<Signal>,
    history: Option<Arc<History>>,
) -> Result<(Arc<Output>, Box<dyn Write + Send>), PtyError> {
    let reader = master.try_clone_reader().map_err(other)?;
    let writer = master.take_writer().map_err(other)?;
    let output = Arc::new(Output::new());
    {
        let output = Arc::clone(&output);
        let look = signals.clone();
        thread("neoc-pty-read", move || {
            read_output(reader, &output, history.as_deref());
            // the process is ending or has ended: the child's thread looks now
            let _ = look.send(Signal::Look);
        })?;
    }
    Ok((output, writer))
}

fn thread(name: &str, body: impl FnOnce() + Send + 'static) -> Result<(), PtyError> {
    std::thread::Builder::new()
        .name(name.to_owned())
        .stack_size(THREAD_STACK)
        .spawn(body)
        .map(drop)
        .map_err(|e| PtyError::Other {
            reason: format!("the terminal's thread could not be started: {e}"),
        })
}

/// The crate's command for `command`. The directory is checked here: the crate falls back to the home directory
/// without a word when the one it was given is not there.
fn builder(command: Command) -> Result<CommandBuilder, PtyError> {
    let mut builder = match &command.program {
        Some(program) => {
            let mut builder = CommandBuilder::new(program);
            builder.args(&command.args);
            builder
        }
        None => CommandBuilder::new_default_prog(),
    };
    if let Some(cwd) = &command.cwd {
        existing_dir(cwd).map_err(|reason| PtyError::Spawn { reason })?;
        builder.cwd(cwd);
    }
    for (name, value) in &command.env {
        builder.env(name, value);
    }
    Ok(builder)
}

/// The reader's thread: the terminal's output into the buffer until its other end is closed.
fn read_output(mut reader: Box<dyn Read + Send>, output: &Output, history: Option<&History>) {
    let mut chunk = vec![0; READ_CHUNK];
    let end = loop {
        match reader.read(&mut chunk) {
            Ok(0) => break Ok(()),
            Ok(n) => {
                match history {
                    // a session: never wait for a reader; the bytes are kept for polls
                    Some(history) => history.push(&chunk[..n]),
                    None => {
                        if !output.push_blocking(&chunk[..n]) {
                            return;
                        }
                    }
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) => break Err(e.to_string()),
        }
    };
    output.finish(end);
}

/// The child's thread: look at the process until it has ended, end it when told to (or when the terminal is
/// dropped), and say how it ended. The process is signalled only here and only before it is reaped, so a signal can
/// never reach another process that was given its id.
fn watch_child(
    mut child: Box<dyn Child + Send + Sync>,
    signals: &mpsc::Receiver<Signal>,
    exit: &Exit,
) {
    let mut pause = POLL_SOON;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Ok(None) => {}
            Err(e) => break Err(e),
        }
        match signals.recv_timeout(pause) {
            Ok(Signal::Look) => pause = POLL_SOON,
            Err(RecvTimeoutError::Timeout) => pause = (pause * 2).min(POLL),
            // The crate's kill: a hangup, a grace for the process to end by itself, then the kill that cannot be
            // refused. Then the wait that reaps it.
            Ok(Signal::Kill) | Err(RecvTimeoutError::Disconnected) => {
                let _ = child.kill();
                break child.wait();
            }
        }
    };
    exit.say(match status {
        Ok(status) => Ended::Status(ExitStatus {
            exit_code: status.exit_code(),
            signal: status.signal().map(str::to_owned),
            success: status.success(),
        }),
        Err(e) => Ended::Failed(format!("the process could not be waited for: {e}")),
    });
}

#[cfg(test)]
#[path = "terminal_tests.rs"]
mod tests;

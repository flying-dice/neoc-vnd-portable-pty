//! The bytes between a script and the process on a terminal: the bounded buffer the reader thread fills and a read
//! empties, and the limits of a read and a write.
//!
//! [`Output`] holds what the process wrote and the script has not read yet, up to [`OUTPUT_BUFFER`] bytes. Its reader
//! (a thread of the terminal) waits for room, so a script that reads slowly slows the process down instead of filling
//! memory. A script's read blocks the calling thread until there is something to take: a native module cannot yield.

use std::collections::VecDeque;

use parking_lot::{Condvar, Mutex};

/// The most bytes one read returns, and how many it returns when it is not told.
pub(crate) const MAX_READ: usize = 64 * 1024;

/// The most bytes one write takes.
pub(crate) const MAX_WRITE: usize = 1024 * 1024;

/// The most output held between the process and the script. Past it the reader waits, the operating system's own
/// buffer fills, and the process waits in its write.
pub(crate) const OUTPUT_BUFFER: usize = 256 * 1024;

/// How much a reader asks the operating system for at a time.
pub(crate) const READ_CHUNK: usize = 64 * 1024;

/// A read's `max`: from 1 to [`MAX_READ`] bytes, and [`MAX_READ`] when it is not said.
pub(crate) fn read_size(max: Option<u32>) -> Result<usize, String> {
    match max.map(usize::try_from) {
        None => Ok(MAX_READ),
        Some(Ok(max)) if (1..=MAX_READ).contains(&max) => Ok(max),
        Some(_) => Err(format!("`max` must be a whole number from 1 to {MAX_READ}")),
    }
}

/// The bytes of one write: at most [`MAX_WRITE`] of them.
pub(crate) fn write_data(data: Vec<u8>) -> Result<Vec<u8>, String> {
    if data.len() > MAX_WRITE {
        Err(format!("one write takes at most {MAX_WRITE} bytes"))
    } else {
        Ok(data)
    }
}

struct State {
    bytes: VecDeque<u8>,
    /// Set once the reader stopped: `Ok` at the end of the output, `Err` when reading failed (said by one read).
    ended: Option<Result<(), String>>,
    closed: bool,
}

/// The output a process wrote and the script has not read yet.
pub(crate) struct Output {
    state: Mutex<State>,
    /// Told when there is something for a read: bytes, the end, or a close.
    readable: Condvar,
    /// Told when the reader may go on: there is room, or the stream is closed.
    room: Condvar,
}

/// What a read returns.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Read {
    Bytes(Vec<u8>),
    /// The end of the output, or a closed stream.
    End,
    /// Reading failed, in the operating system's words. Said once; the read after it is the end.
    Failed(String),
}

impl Output {
    pub(crate) fn new() -> Self {
        Self {
            state: Mutex::new(State {
                bytes: VecDeque::new(),
                ended: None,
                closed: false,
            }),
            readable: Condvar::new(),
            room: Condvar::new(),
        }
    }

    /// For the reader's thread: wait for room, then add what it read. `false` once the stream is closed: the reader
    /// stops (what it read is dropped).
    pub(crate) fn push_blocking(&self, chunk: &[u8]) -> bool {
        let mut state = self.state.lock();
        while !state.closed && state.bytes.len() >= OUTPUT_BUFFER {
            self.room.wait(&mut state);
        }
        if state.closed {
            return false;
        }
        state.bytes.extend(chunk);
        drop(state);
        self.readable.notify_all();
        true
    }

    /// The reader stopped: at the end of the output (`Ok`), or because reading failed.
    pub(crate) fn finish(&self, end: Result<(), String>) {
        self.state.lock().ended = Some(end);
        self.readable.notify_all();
    }

    /// Has the reader stopped? Nobody holds the terminal's far end any more, or reading failed.
    pub(crate) fn ended(&self) -> bool {
        self.state.lock().ended.is_some()
    }

    /// Drop what was not read, end every read and free a reader that waits for room.
    pub(crate) fn close(&self) {
        {
            let mut state = self.state.lock();
            state.closed = true;
            state.bytes = VecDeque::new();
        }
        self.readable.notify_all();
        self.room.notify_all();
    }

    /// Wait until there is something to take, then take at most `max` bytes of it: as soon as there are any.
    pub(crate) fn read(&self, max: usize) -> Read {
        let mut state = self.state.lock();
        loop {
            if state.closed {
                return Read::End;
            }
            if !state.bytes.is_empty() {
                let n = max.min(state.bytes.len());
                // copied as slices: the buffer is a ring, so the bytes lie in at most two
                let (head, tail) = state.bytes.as_slices();
                let mut bytes = Vec::with_capacity(n);
                let first = head.len().min(n);
                bytes.extend_from_slice(&head[..first]);
                bytes.extend_from_slice(&tail[..n - first]);
                state.bytes.drain(..n);
                drop(state);
                self.room.notify_all();
                return Read::Bytes(bytes);
            }
            match &mut state.ended {
                None => self.readable.wait(&mut state),
                Some(Ok(())) => return Read::End,
                // said once; then it is the end
                Some(end) => {
                    return match std::mem::replace(end, Ok(())) {
                        Err(message) => Read::Failed(message),
                        Ok(()) => Read::End,
                    };
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn held(&self) -> usize {
        self.state.lock().bytes.len()
    }
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;

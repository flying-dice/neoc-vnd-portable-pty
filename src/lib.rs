//! `require("@portable_pty")`: pseudo-terminals as a native neoc module, over the `portable-pty` crate (the terminal
//! layer of WezTerm). It is the `vnd:portable_pty` module of earlier neoc releases (the `_legacy` crate): the same
//! `spawn_command`, the same `Pty` handle and the same typed errors.
//!
//! ```lua
//! local portable_pty = require("@portable_pty")
//!
//! -- one command
//! local ls = assert(portable_pty.spawn_command({ program = "ls", args = { "-l" }, cwd = "/tmp" }))
//! while true do
//!     local output, err = ls:read()
//!     if not output then
//!         assert(err == nil, tostring(err)) -- the end of the output (err is nil) or a failure
//!         break
//!     end
//!     io.write(output)
//! end
//! local status = assert(ls:wait())
//! print(status.exit_code)
//! ls:close()
//!
//! -- the user's default shell, in their home directory
//! local shell = assert(portable_pty.spawn_command({ rows = 24, cols = 80, env = { TERM = "xterm-256color" } }))
//! assert(shell:write("echo hello\n"))
//! ```
//!
//! **One handle.** The crate opens a pair (`openpty`) and starts a command on its far end (`spawn_command`); here
//! one call does both and returns one `Pty`: the near end of the terminal (`read`, `write`, `resize`) and the
//! process on it (`process_id`, `wait`, `kill`).
//!
//! **Errors.** A call returns `(value, nil)` or `(nil, err)`, where `err` is a `PtyError`: its `kind` is stable, and
//! what the crate or the operating system said is its `reason`. An argument of the wrong type is raised.
//!
//! **Waiting.** A native module cannot yield, so `read`, `write` and `wait` **block the script** until they have
//! something to return: `read` until the process has written (or the output has ended), `write` until the terminal has
//! taken the bytes, `wait` until the process has ended. The process runs and its output is collected on threads of the
//! terminal meanwhile; other coroutines of the script do not run. A script that must not wait for ever starts the
//! process with a command that ends (a `timeout 5 cmd`, say) or ends it with `kill()` from another place; there is no
//! read with a timeout. The crate's own reads and waits block, so each terminal has two threads that do them (the
//! reader's and the process's), not the engine's.
//!
//! **Limits.** A read returns at most 64 KiB and a write takes at most 1 MiB; at most 256 KiB of output wait for the
//! script, and a process that writes more waits until they are read. A size is 1 to 32767 rows and columns. Nothing
//! limits how many terminals a script opens.
//!
//! **What starting a command means.** The process runs as the user the engine runs as, with that user's
//! environment: it can do what that user can. A native module has the process's full power, so it is granted by its
//! library name (`--allow portable_pty`, or `{ "allow": ["portable_pty"] }` in `neoc.json`), and a script that holds the
//! grant is trusted with the machine. Grant it to the apps that need it, and no others.
//!
//! **Lifetime.** A terminal belongs to the script that opened it. `close()` and the handle being collected do the
//! same: the process is ended (hung up, then killed) and the terminal is let go of. A handle the script still holds
//! when it ends is collected as the engine closes its state.
//!
//! **Unix only.** Native modules are not supported on Windows, so this port has no ConPTY: the module
//! the older releases had for Windows is not here.
//!
//! The API's rules:
//! - An error is a typed `PtyError` (`err.kind`, `err.reason`).
//! - Options of the wrong shape (no table, an unknown key, a value of the wrong type) are raised with their place, as
//!   every wrong argument is. What the shape does not say (an empty program, a NUL byte, too many arguments, a size of
//!   0 or past 32767, `args` without `program`) is an `invalid_input` error.
//! - `read`'s `max` and the rows and columns of `resize` are whole numbers: a fraction, a negative number or NaN is
//!   raised; a `max` of 0 or past 65536 and a size of 0 or past 32767 are `invalid_input`.
//! - `program` and `cwd` are paths and need not be UTF-8.

// What mlua-ir's macros imply for the module below: a script's value is read before the call, so a function takes it
// owned (`needless_pass_by_value`), and a module is named after what it exposes (`module_inception`).
#![allow(clippy::needless_pass_by_value, clippy::module_inception)]

use neoc_module::mlua_ir;

mod options;
mod path;
mod registry;
mod stream;
mod terminal;

/// Pseudo-terminals for neoc, over the `portable-pty` crate.
#[mlua_ir::module("portable_pty")]
mod api {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use super::mlua_ir;
    use super::options;
    use super::path::OsPath;
    use super::registry;
    use super::stream::{self, Read};
    use super::terminal::Terminal;
    use mlua_ir::{Bytes, LuaError, Object, Options, Shape};
    use serde::{Deserialize, Serialize};

    /// Why a call of this module failed. The kind is stable; `reason` is the crate's or the operating system's
    /// wording, for a log, and may change.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, thiserror::Error, LuaError)]
    #[serde(tag = "kind", rename_all = "snake_case")]
    pub enum PtyError {
        /// An option or an argument was refused before anything was started or sent.
        #[error("{reason}")]
        InvalidInput {
            /// What was refused, and why.
            reason: String,
        },
        /// The command could not be started: there is no such program, it is not executable, `cwd` is not a
        /// directory, or the operating system refused the terminal or the process.
        #[error("{reason}")]
        Spawn {
            /// What the crate or the operating system said.
            reason: String,
        },
        /// The terminal was closed (by `close`, or when its handle was collected).
        #[error("the terminal is closed")]
        Closed,
        /// Reading from the terminal or writing to it failed, or the operating system did not say how the process
        /// ended.
        #[error("{reason}")]
        Io {
            /// What the operating system said.
            reason: String,
        },
        /// Anything else, reported and never hidden.
        #[error("{reason}")]
        Other {
            /// What went wrong.
            reason: String,
        },
    }

    /// What `spawn_command` starts, and the size of the terminal it starts it on.
    #[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize, Options)]
    pub struct Spawn {
        /// The program: a path, or a name looked up in `PATH`. Without it the user's default shell is started,
        /// as a login shell: `$SHELL`, else the one of the password database, else `/bin/sh`.
        pub program: Option<OsPath>,
        /// The program's arguments, at most 1024. They need `program`: the default shell takes none.
        pub args: Option<Vec<String>>,
        /// The directory the command starts in; the user's home directory when not given (not the engine's working
        /// directory).
        pub cwd: Option<OsPath>,
        /// Variables added to the environment the engine's process has, replacing one of the same name; nothing is
        /// taken away. At most 1024. `TERM` is whatever that environment says unless it is set here
        /// (`xterm-256color` for a terminal that draws like xterm).
        pub env: Option<BTreeMap<String, String>>,
        /// The rows of the terminal, from 1 to 32767; 24 when not given.
        pub rows: Option<u16>,
        /// The columns of the terminal, from 1 to 32767; 80 when not given.
        pub cols: Option<u16>,
    }

    /// How a process ended.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Shape)]
    pub struct ExitStatus {
        /// The code it ended with: 0 to 255, and 1 when a signal ended it.
        pub exit_code: u32,
        /// The operating system's words for the signal that ended it, which differ between systems; none when it
        /// ended by itself.
        pub signal: Option<String>,
        /// It ended by itself with code 0.
        pub success: bool,
    }

    /// A terminal and the process on it: what `spawn_command` returns. Copies of the handle are the same terminal;
    /// it is closed when the last one is collected.
    #[derive(Clone, Object)]
    pub struct Pty {
        terminal: Arc<Terminal>,
        /// The id of a session (`open`): `close` takes it out of the registry.
        id: Option<String>,
    }

    /// What `output` returns.
    #[derive(Debug, Clone, PartialEq, Eq, Serialize, Shape)]
    pub struct SessionOutput {
        /// The text written from `after` on, at most `max` bytes (a character cut at the end is left for the next call).
        pub data: String,
        /// The offset to pass as `after` next time.
        pub next: u64,
        /// The process has ended and its output was read to the end.
        pub exited: bool,
        /// The exit code once `exited`.
        pub exit_code: Option<u32>,
        /// Output between `after` and `data` was dropped: the session keeps the last 256 KiB.
        pub truncated: bool,
    }

    #[mlua_ir::object]
    impl Pty {
        /// Wait for output and return it: the bytes the process wrote, at most `max` of them (from 1 to 65536, the
        /// default), as soon as there are any. The bytes are what a terminal receives: text in the process's
        /// encoding with its escape sequences, and a read may end in the middle of a character.
        ///
        /// `nil` without an error is the end of the output: every process that had the terminal open is gone, or
        /// the terminal was closed. An error is a failure: `io` when reading failed (the read after it is the end),
        /// `invalid_input` for a `max` out of range. At most 256 KiB of output wait to be read: a process that
        /// writes more waits in its write until the script reads.
        ///
        /// This blocks the script until there is output or its end: a process that stays silent keeps a read
        /// waiting. It is not for a session (`open`): that is `invalid_input`, use `output`.
        ///
        /// ```luau
        /// local function output(pty)
        ///     local seen = ""
        ///     while true do
        ///         local bytes, err = pty:read()
        ///         assert(err == nil, tostring(err))
        ///         if bytes == nil then
        ///             return seen
        ///         end
        ///         seen ..= bytes
        ///     end
        /// end
        /// local pty = assert(portable_pty.spawn_command({ program = "/bin/sh", args = { "-c", "printf hello" } }))
        /// assert(output(pty) == "hello")
        /// local _, err = pty:read(0)
        /// assert(err ~= nil and err.kind == "invalid_input")
        /// ```
        pub fn read(&self, max: Option<u32>) -> Result<Option<Bytes>, PtyError> {
            let max = stream::read_size(max).map_err(|reason| PtyError::InvalidInput { reason })?;
            if self.terminal.is_session() {
                return Err(PtyError::InvalidInput {
                    reason: "a session is polled with `output`, not `read`".to_owned(),
                });
            }
            match self.terminal.output().read(max) {
                Read::Bytes(bytes) => Ok(Some(Bytes(bytes))),
                Read::End => Ok(None),
                Read::Failed(reason) => Err(PtyError::Io { reason }),
            }
        }

        /// Send bytes to the process as its input, as if typed: `true` once the terminal has taken them all. A
        /// line ends with `\r` or `\n` as the program on the terminal expects (a shell takes either). At most
        /// 1 MiB a call (`invalid_input` past that). A process that does not read its input makes the write wait,
        /// and with it the script.
        ///
        /// `closed` after `close()`; `io` when the terminal refuses the bytes (every process on it is gone).
        ///
        /// ```luau
        /// local pty = assert(portable_pty.spawn_command({ program = "/bin/sh", args = { "-c", "stty -echo; cat" } }))
        /// assert(pty:write("typed\n") == true)
        /// local seen = ""
        /// while not string.find(seen, "typed", 1, true) do
        ///     seen ..= assert(pty:read())
        /// end
        /// pty:close()
        /// local _, err = pty:write("late")
        /// assert(err ~= nil and err.kind == "closed")
        /// ```
        pub fn write(&self, data: Bytes) -> Result<(), PtyError> {
            let data =
                stream::write_data(data.0).map_err(|reason| PtyError::InvalidInput { reason })?;
            self.terminal.write(&data)
        }

        /// Tell the terminal its new size, each from 1 to 32767 (`invalid_input` otherwise): `true`. The process
        /// in the foreground is told by the operating system (`SIGWINCH`). `closed` after `close()`.
        ///
        /// ```luau
        /// local pty = assert(portable_pty.spawn_command({ program = "/bin/sh", args = { "-c", "sleep 5" } }))
        /// assert(pty:resize(40, 100) == true)
        /// local _, err = pty:resize(0, 100)
        /// assert(err ~= nil and err.kind == "invalid_input")
        /// pty:close()
        /// ```
        pub fn resize(&self, rows: u16, cols: u16) -> Result<(), PtyError> {
            let (rows, cols) = options::size(rows, cols)?;
            self.terminal.resize(rows, cols)
        }

        /// The id of the process `spawn_command` started, while it runs. `nil` once it has ended or the terminal
        /// is closed: the number is then the operating system's to give to another process.
        ///
        /// ```luau
        /// local pty = assert(portable_pty.spawn_command({ program = "/bin/sh", args = { "-c", "sleep 5" } }))
        /// assert(type(pty:process_id()) == "number")
        /// pty:close()
        /// assert(pty:process_id() == nil)
        /// ```
        pub fn process_id(&self) -> Option<u32> {
            self.terminal.process_id()
        }

        /// Wait for the process to end and return how it ended. It may be called again, and after `close()`: the
        /// answer is the same. The output can outlive the process (a child of it still writes): read to the end for
        /// all of it. `io` when the operating system does not say how the process ended.
        ///
        /// This blocks the script until the process has ended: one that runs for ever keeps it waiting.
        ///
        /// ```luau
        /// local pty = assert(portable_pty.spawn_command({ program = "/bin/sh", args = { "-c", "exit 7" } }))
        /// local status = assert(pty:wait())
        /// assert(status.exit_code == 7 and status.success == false and status.signal == nil)
        /// ```
        pub fn wait(&self) -> Result<ExitStatus, PtyError> {
            self.terminal.wait()
        }

        /// End the process: it is sent a hangup (`SIGHUP`, what a terminal that goes away sends) and, if it still
        /// runs a quarter of a second later, the kill it cannot refuse (`SIGKILL`). It returns at once: `wait()`
        /// says when the process is gone. A process that has ended is left alone. The process's own children are
        /// not signalled here: the operating system hangs up those in the terminal's foreground when the process
        /// ends.
        ///
        /// ```luau
        /// local pty = assert(portable_pty.spawn_command({ program = "/bin/sh", args = { "-c", "sleep 5" } }))
        /// pty:kill()
        /// local status = assert(pty:wait())
        /// assert(status.success == false and status.signal ~= nil)
        /// ```
        pub fn kill(&self) {
            self.terminal.kill();
        }

        /// End the process as `kill()` does and let go of the terminal: output not yet read is dropped, every
        /// `read`, waiting or later, returns `nil`, and `write` and `resize` fail with `closed`. `wait()` still
        /// says how the process ended. Closing again does nothing. A terminal is also closed when its handle is
        /// collected.
        ///
        /// ```luau
        /// local pty = assert(portable_pty.spawn_command({ program = "/bin/sh", args = { "-c", "sleep 5" } }))
        /// pty:close()
        /// local bytes, err = pty:read()
        /// assert(bytes == nil and err == nil)
        /// assert(pty:wait() ~= nil)
        /// pty:close()
        /// ```
        pub fn close(&self) {
            if let Some(id) = &self.id {
                registry::remove(id);
            }
            self.terminal.close();
        }

        /// Session output, without waiting: what the process wrote from the absolute offset `after` (0 when not given:
        /// the start), at most `max` bytes (from 1 to 65536, the default), as text: bytes that are not UTF-8 come as U+FFFD. Poll with `after = next` of the last
        /// call. Any VM can poll the same session, so the output is kept (the last 256 KiB), not taken. Only for a
        /// session (`open`); `invalid_input` for a terminal from `spawn_command`.
        pub fn output(
            &self,
            after: Option<f64>,
            max: Option<u32>,
        ) -> Result<SessionOutput, PtyError> {
            let max = stream::read_size(max).map_err(|reason| PtyError::InvalidInput { reason })?;
            let after = match after {
                None => 0,
                Some(a) if a >= 0.0 && a.fract() == 0.0 && a < 9.0e15 => a as u64,
                Some(_) => {
                    return Err(PtyError::InvalidInput {
                        reason: "`after` must be a whole number from 0".to_owned(),
                    });
                }
            };
            let Some((chunk, exit)) = self.terminal.poll(after, max) else {
                return Err(PtyError::InvalidInput {
                    reason: "`output` is for a session from `open`".to_owned(),
                });
            };
            Ok(SessionOutput {
                data: String::from_utf8_lossy(&chunk.data).into_owned(),
                next: chunk.next,
                exited: exit.is_some(),
                exit_code: exit.map(|e| e.exit_code),
                truncated: chunk.truncated,
            })
        }
    }

    /// Open a pseudo-terminal and start a command on it: a `Pty`. Without options it is the user's default shell
    /// in their home directory, on a terminal of 24 rows by 80 columns.
    ///
    /// The process runs as the engine's user and can do what that user can: a script given this module is trusted
    /// with the machine.
    ///
    /// Errors: `invalid_input` for a command the operating system would not take (an empty program, a NUL byte,
    /// more than 1024 arguments or variables, `args` without `program`) and for a size of 0 or past 32767; `spawn`
    /// when the command could not be started (no such program, not executable, `cwd` is not a directory, or the
    /// system refused the terminal or the process).
    ///
    /// The terminal is closed, and the process ended, by `close()` and when the handle is collected.
    ///
    /// ```luau
    /// local pty, err = portable_pty.spawn_command({ program = "/nowhere/neoc-no-such-program" })
    /// assert(pty == nil and err ~= nil and err.kind == "spawn")
    /// local shell = assert(portable_pty.spawn_command({ program = "/bin/sh", args = { "-c", "exit 0" }, rows = 30, cols = 100 }))
    /// assert(assert(shell:wait()).success)
    /// ```
    pub fn spawn_command(opts: Spawn) -> Result<Pty, PtyError> {
        let command = options::command(opts)?;
        let terminal = Terminal::spawn(command)?;
        Ok(Pty {
            terminal: Arc::new(terminal),
            id: None,
        })
    }

    /// Open a session: start a command as `spawn_command` does and keep it in the library's registry under a new
    /// id, which is returned. The registry is process-wide, so any VM of the process reaches the session by its id
    /// with `session`, and the session outlives the handle and the VM that opened it: it ends at `close()` (or after
    /// an hour with no `session` call). Its output is read by a thread of the session and kept (`output`); nothing
    /// waits for the script.
    ///
    /// ```luau
    /// local id = assert(portable_pty.open({ program = "/bin/sh", args = { "-c", "sleep 5" } }))
    /// assert(type(id) == "string")
    /// assert(portable_pty.session(id)):close()
    /// ```
    pub fn open(opts: Spawn) -> Result<String, PtyError> {
        let command = options::command(opts)?;
        let terminal = Arc::new(Terminal::spawn_session(command)?);
        Ok(registry::insert(terminal))
    }

    /// The session `id` names, or `nil` when there is none (closed, expired, or never opened).
    ///
    /// ```luau
    /// assert(portable_pty.session("no-such-session") == nil)
    /// ```
    pub fn session(id: String) -> Option<Pty> {
        registry::get(&id).map(|terminal| Pty {
            terminal,
            id: Some(id),
        })
    }
}

neoc_module::module!(portable_pty, api);

#[cfg(all(test, not(feature = "module")))]
#[path = "lib_tests.rs"]
mod tests;

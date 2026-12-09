//! What the options of `portable_pty.spawn_command` say, checked before anything is started.
//!
//! The shape of the options is the module's typed table (`Spawn`), read by mlua-ir: a field of the wrong type or an
//! unknown key never gets here. What is checked here is what the type does not say: what the operating system would
//! not take (an empty program, a NUL byte, too many arguments), a size no platform holds, and arguments without a
//! program.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::api::{PtyError, Spawn};

/// The size of a terminal the crate opens when none is given: `portable_pty::PtySize::default()`.
pub(crate) const DEFAULT_ROWS: u16 = 24;
pub(crate) const DEFAULT_COLS: u16 = 80;

/// The most rows or columns a terminal has: the largest size every platform can be asked for.
pub(crate) const MAX_SIZE: u16 = 32_767;

/// The most arguments a command takes, and the most environment variables.
pub(crate) const MAX_ITEMS: usize = 1024;

/// The longest program, argument, directory or environment value, in bytes. The operating system has its own limit
/// on all of them together, and a command past that fails when it is started.
pub(crate) const MAX_TEXT: usize = 128 * 1024;

/// The command of one `spawn_command`, as plain data.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Command {
    /// `None` is the user's default shell (`CommandBuilder::new_default_prog`).
    pub(crate) program: Option<PathBuf>,
    pub(crate) args: Vec<String>,
    pub(crate) cwd: Option<PathBuf>,
    /// Added to the environment the process has.
    pub(crate) env: BTreeMap<String, String>,
    pub(crate) rows: u16,
    pub(crate) cols: u16,
}

/// An option that was refused, and why: `option "<option>" <reason>`.
fn refuse(option: &str, reason: &str) -> PtyError {
    PtyError::InvalidInput {
        reason: format!("option \"{option}\" {reason}"),
    }
}

/// Bytes the operating system takes as they are: no NUL byte, and not longer than [`MAX_TEXT`].
fn text(option: &str, bytes: &[u8]) -> Result<(), PtyError> {
    if bytes.contains(&0) {
        return Err(refuse(option, "cannot contain a NUL byte"));
    }
    if bytes.len() > MAX_TEXT {
        return Err(refuse(
            option,
            &format!("holds a string longer than {MAX_TEXT} bytes"),
        ));
    }
    Ok(())
}

fn too_many(option: &str) -> PtyError {
    refuse(option, &format!("holds more than {MAX_ITEMS} entries"))
}

/// A path option: not empty, and bytes the operating system takes.
fn path(option: &str, path: &Path, what: &str) -> Result<(), PtyError> {
    let bytes = path.as_os_str().as_encoded_bytes();
    if bytes.is_empty() {
        return Err(refuse(option, &format!("must be {what}")));
    }
    text(option, bytes)
}

fn args(option: &str, args: &[String]) -> Result<(), PtyError> {
    if args.len() > MAX_ITEMS {
        return Err(too_many(option));
    }
    args.iter().try_for_each(|arg| text(option, arg.as_bytes()))
}

fn env(option: &str, env: &BTreeMap<String, String>) -> Result<(), PtyError> {
    if env.len() > MAX_ITEMS {
        return Err(too_many(option));
    }
    for (name, value) in env {
        if name.is_empty() || name.contains('=') || name.contains('\0') {
            return Err(refuse(
                option,
                "holds a name that is empty or contains `=` or a NUL byte",
            ));
        }
        text(option, value.as_bytes())?;
    }
    Ok(())
}

/// The command the options say (none is the default shell at the default size).
pub(crate) fn command(spawn: Spawn) -> Result<Command, PtyError> {
    if let Some(program) = &spawn.program {
        path(
            "program",
            program.as_ref(),
            "the name or the path of a program",
        )?;
    }
    let arguments = spawn.args.unwrap_or_default();
    args("args", &arguments)?;
    if spawn.program.is_none() && !arguments.is_empty() {
        return Err(PtyError::InvalidInput {
            reason: "option \"args\" needs \"program\": the default shell takes no arguments"
                .to_owned(),
        });
    }
    if let Some(cwd) = &spawn.cwd {
        path("cwd", cwd.as_ref(), "the path of a directory")?;
    }
    let variables = spawn.env.unwrap_or_default();
    env("env", &variables)?;
    Ok(Command {
        program: spawn.program.map(|program| program.0),
        args: arguments,
        cwd: spawn.cwd.map(|cwd| cwd.0),
        env: variables,
        rows: dimension("rows", spawn.rows.unwrap_or(DEFAULT_ROWS))?,
        cols: dimension("cols", spawn.cols.unwrap_or(DEFAULT_COLS))?,
    })
}

/// The `(rows, cols)` of a `resize`.
pub(crate) fn size(rows: u16, cols: u16) -> Result<(u16, u16), PtyError> {
    Ok((dimension("rows", rows)?, dimension("cols", cols)?))
}

/// The rows or the columns of a terminal: from 1 to [`MAX_SIZE`].
fn dimension(option: &str, n: u16) -> Result<u16, PtyError> {
    if (1..=MAX_SIZE).contains(&n) {
        Ok(n)
    } else {
        Err(refuse(
            option,
            &format!("must be a whole number from 1 to {MAX_SIZE}"),
        ))
    }
}

/// Check that `cwd` is a directory. It is checked here and not left to the start of the command: the crate falls
/// back to the home directory without a word when the one it was given is not there.
pub(crate) fn existing_dir(cwd: &Path) -> Result<(), String> {
    if cwd.is_dir() {
        Ok(())
    } else {
        Err(format!(
            "the directory `{}` does not exist or is not a directory",
            cwd.display()
        ))
    }
}

#[cfg(test)]
#[path = "options_tests.rs"]
mod tests;

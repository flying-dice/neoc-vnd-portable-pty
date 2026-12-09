//! `portable_pty` against real terminals and real processes, with Luau embedded (`cargo test --lib
//! --no-default-features`): `sh` and what every Unix has beside it (`cat`, `sleep`, `stty`, `yes`). What is refused
//! before anything starts is the same everywhere. `neoc_module::module!` adds the declarations and doc-example tests.
//!
//! A script that blocks for ever would hang its test, so each runs on a thread of its own that the test waits for
//! with a limit.

use std::sync::mpsc;
use std::time::{Duration, Instant};

use neoc_module::mlua::prelude::*;

const TIMEOUT: Duration = Duration::from_secs(60);

/// What every script here starts with: a read that goes on until the output holds `needle`, one that goes on to the
/// end, and the processes the tests share.
const PRELUDE: &str = r#"
    local function read_until(pty, needle, seen)
        seen = seen or ""
        while not string.find(seen, needle, 1, true) do
            local output, err = pty:read()
            assert(err == nil, tostring(err))
            assert(output, "the output ended before `" .. needle .. "`: " .. seen)
            seen ..= output
        end
        return seen
    end
    local function read_all(pty)
        local seen = ""
        while true do
            local output, err = pty:read()
            assert(err == nil, tostring(err))
            if not output then
                return seen
            end
            seen ..= output
        end
    end
    -- `assert` for a call that returns a value or an error: Luau's own takes no error that is not text
    local function check(value, err)
        assert(value, tostring(err))
        return value
    end
    local function spawn(opts)
        return check(portable_pty.spawn_command(opts))
    end
    local function sh(script, opts)
        opts = opts or {}
        opts.program = "/bin/sh"
        opts.args = { "-c", script }
        return spawn(opts)
    end
    -- a process that has said `ready` and then reads its input until it is ended
    local function stays()
        -- `exit 3`: the hangup may reach `cat` as the end of its input before the signal does, and `cat` then
        -- ends with 0; the shell does not
        local pty = sh("echo ready; cat; exit 3")
        read_until(pty, "ready")
        return pty
    end
"#;

/// A Lua state with the module as the global `portable_pty` and `globals` set (name, string value).
fn engine(globals: &[(&str, &str)]) -> Lua {
    let lua = neoc_module::testing::lua();
    let module = crate::portable_pty(&lua).expect("the module opens");
    lua.globals().set("portable_pty", module).expect("global");
    for (name, value) in globals {
        lua.globals().set(*name, *value).expect("global");
    }
    lua
}

fn run_in<R: FromLuaMulti>(lua: &Lua, script: &str) -> R {
    lua.load(format!("{PRELUDE}\n{script}"))
        .eval()
        .unwrap_or_else(|e| panic!("the script failed: {e}"))
}

/// Run `script` in a new engine, on a thread of its own, and wait for it for [`TIMEOUT`].
fn run<R: FromLuaMulti + Send + 'static>(script: &'static str) -> R {
    let (done, result) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = done.send(run_in::<R>(&engine(&[]), script));
    });
    result
        .recv_timeout(TIMEOUT)
        .expect("the script did not end in time")
}

/// Is there a process `pid`? (`kill -0` asks without signalling; a process that was reaped is not there.)
fn alive(pid: u32) -> bool {
    // `sh`'s own `kill`: the kit image has no `kill` program
    std::process::Command::new("sh")
        .args(["-c", &format!("kill -0 {pid}")])
        .stderr(std::process::Stdio::null())
        .status()
        .expect("sh")
        .success()
}

/// Wait for the process `pid` to be gone.
fn gone(pid: u32) {
    let started = Instant::now();
    while alive(pid) {
        assert!(
            started.elapsed() < TIMEOUT,
            "the process {pid} is still running"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

// ---------------------------------------------------------------------------
// a terminal and its process
// ---------------------------------------------------------------------------

#[test]
fn a_terminal_reads_writes_resizes_kills_waits_and_closes() {
    let (first, second, signalled, success): (String, String, bool, bool) = run(r#"
        local pty = sh('echo ready; read line; echo "got:$line"; stty size; read line; stty size; cat', { rows = 24, cols = 80 })
        assert(type(pty:process_id()) == "number")
        read_until(pty, "ready")

        -- what is written is the process's input, and the terminal echoes it as one would
        assert(pty:write("one\n") == true)
        local first = read_until(pty, "24 80")
        assert(string.find(first, "got:one", 1, true), first)

        assert(pty:resize(40, 100) == true)
        assert(pty:write("\n"))
        local second = read_until(pty, "40 100")

        -- `cat` now: it would run for ever
        pty:kill()
        local status = check(pty:wait())
        assert(pty:process_id() == nil, "an ended process has no id")
        -- the end of the output, after whatever was still on its way
        read_all(pty)
        pty:close()
        return first, second, status.signal ~= nil, status.success
    "#);
    assert!(first.contains("24 80"), "{first:?}");
    assert!(second.contains("40 100"), "{second:?}");
    assert!(signalled, "a killed process was ended by a signal");
    assert!(!success);
}

#[test]
fn the_exit_status_is_the_commands_own_and_the_output_ends_with_it() {
    let (code, signal, success, output, again): (u32, Option<String>, bool, String, u32) = run(r#"
        local pty = sh("printf 'bye'; exit 7")
        local status = check(pty:wait())
        local output = read_all(pty)
        -- the answer stays, also after a close
        pty:close()
        return status.exit_code, status.signal, status.success, output, check(pty:wait()).exit_code
    "#);
    assert_eq!((code, success, again), (7, false, 7));
    assert_eq!(signal, None, "it ended by itself");
    assert_eq!(output, "bye");

    let (code, success): (u32, bool) = run(r#"
        local status = check(sh("true"):wait())
        return status.exit_code, status.success
    "#);
    assert_eq!((code, success), (0, true));
}

#[test]
fn the_command_gets_its_arguments_directory_and_environment() {
    let dir = tempfile::tempdir().expect("dir");
    let resolved = dir.path().canonicalize().expect("canonicalize");
    let lua = engine(&[("DIR", dir.path().to_str().expect("utf-8"))]);
    let output: String = run_in(
        &lua,
        r#"
        local pty = spawn({
            program = "sh",
            args = { "-c", 'echo "$0|$1|$NEOC_PTY_TEST|$TERM|$(pwd -P)|${HOME:+home}|end"', "zero", "arg one" },
            cwd = DIR,
            env = { NEOC_PTY_TEST = "set here", TERM = "xterm-256color" },
        })
        return read_until(pty, "|end")
        "#,
    );
    // a bare name is found in PATH, the environment is the process's own plus `env`
    let expected = format!(
        "zero|arg one|set here|xterm-256color|{}|home|end",
        resolved.display()
    );
    assert!(output.contains(&expected), "{output:?} lacks {expected:?}");
}

#[test]
fn without_a_program_it_is_the_users_shell_in_their_home() {
    // the shell reads the user's own start-up files, so the test asks it for nothing but to leave
    let exited: bool = run(r#"
        local pty = check(portable_pty.spawn_command())
        assert(type(pty:process_id()) == "number")
        pty:kill()
        local status = check(pty:wait())
        return status.exit_code ~= nil
    "#);
    assert!(exited);
}

#[test]
fn a_process_that_ignores_the_hangup_is_killed_after_the_grace() {
    let started = Instant::now();
    let (pid, signal): (u32, String) = run(r#"
        local pty = sh('trap "" HUP; echo ready; exec sleep 1000')
        read_until(pty, "ready")
        local pid = pty:process_id()
        pty:kill()
        return pid, check(pty:wait()).signal
    "#);
    assert!(
        started.elapsed() >= Duration::from_millis(150),
        "the process was given no time to end by itself"
    );
    assert!(signal.to_lowercase().contains("kill"), "{signal:?}");
    assert!(!alive(pid));
}

#[test]
fn a_read_is_bounded_and_a_flood_waits_for_the_reader() {
    let (longest, total): (usize, usize) = run(r#"
        -- left alone, the process fills what is kept for the script and then waits in its write (the bound itself
        -- is held by `stream_tests`)
        local pty = sh("yes 0123456789")
        local longest, total = 0, 0
        for _ = 1, 200 do
            local output = check(pty:read(1000))
            assert(#output >= 1, "a read returns something or the end")
            longest = math.max(longest, #output)
            total += #output
        end
        local whole = check(pty:read())
        assert(#whole <= 65536)
        pty:close()
        return longest, total
    "#);
    assert!(longest <= 1000, "a read returned {longest} bytes");
    assert!(total >= 200);
}

#[test]
fn a_buffer_is_input_as_a_string_is() {
    let output: String = run(r#"
        local pty = sh("stty -echo; echo ready; cat")
        read_until(pty, "ready")
        local data = buffer.fromstring("from a buffer\n")
        assert(pty:write(data))
        local seen = read_until(pty, "from a buffer")
        pty:close()
        return seen
    "#);
    assert!(output.contains("from a buffer"), "{output:?}");
}

// ---------------------------------------------------------------------------
// what cannot be started
// ---------------------------------------------------------------------------

#[test]
fn a_missing_program_is_a_spawn_error() {
    let (by_path, by_name, kind, op): (String, String, String, String) = run(r#"
        local pty, err = portable_pty.spawn_command({ program = "/nowhere/neoc-no-such-program" })
        assert(pty == nil)
        local named, name_err = portable_pty.spawn_command({ program = "neoc-no-such-program", args = { "x" } })
        assert(named == nil and name_err.kind == "spawn")
        assert(err.reason == err.message)
        return tostring(err), tostring(name_err), err.kind, err.op
    "#);
    assert!(
        by_path.starts_with("portable_pty.spawn_command: spawn: "),
        "{by_path}"
    );
    assert!(by_path.contains("neoc-no-such-program"), "{by_path}");
    assert!(
        by_name.starts_with("portable_pty.spawn_command: spawn: "),
        "{by_name}"
    );
    assert_eq!(
        (kind.as_str(), op.as_str()),
        ("spawn", "portable_pty.spawn_command")
    );
}

#[test]
fn a_directory_that_is_not_there_is_a_spawn_error_not_the_home_directory() {
    let reason: String = run(r#"
        local pty, err = portable_pty.spawn_command({ cwd = "/nowhere/neoc-no-such-directory" })
        assert(pty == nil)
        assert(err.kind == "spawn")
        return err.reason
    "#);
    assert!(
        reason.contains("/nowhere/neoc-no-such-directory"),
        "{reason}"
    );
}

#[test]
fn what_is_not_a_command_is_refused_before_anything_starts() {
    let (): () = run(r#"
        -- what the shape of the options does not say is an `invalid_input` error
        local function refused(opts, needle)
            local pty, err = portable_pty.spawn_command(opts)
            assert(pty == nil, "accepted")
            assert(err.kind == "invalid_input", tostring(err))
            assert(string.find(tostring(err), "portable_pty.spawn_command: invalid_input: ", 1, true) == 1, tostring(err))
            assert(string.find(err.reason, needle, 1, true), err.reason)
        end
        refused({ program = "" }, "\"program\"")
        refused({ args = { "-l" } }, "needs \"program\"")
        refused({ program = "sh", args = { "a\0b" } }, "\"args\"")
        refused({ program = "sh", args = table.create(1025, "") }, "more than")
        refused({ cwd = "" }, "\"cwd\"")
        refused({ program = "sh", env = { ["A=B"] = "1" } }, "\"env\"")
        refused({ program = "sh", rows = 0 }, "\"rows\"")
        refused({ program = "sh", cols = 40000 }, "\"cols\"")
        refused({ program = "a\0b" }, "NUL")
        local _, err = portable_pty.spawn_command({ rows = 0 })
        assert(err.message ~= "" and tostring(err) == "portable_pty.spawn_command: invalid_input: " .. err.message)

        -- what is not of the shape is raised, with its place
        local function raised(opts, needle)
            local ok, message = pcall(portable_pty.spawn_command, opts)
            assert(ok == false, "accepted")
            message = tostring(message)
            assert(string.find(message, "portable_pty.spawn_command: argument #1 'opts'", 1, true), message)
            assert(string.find(message, needle, 1, true), message)
        end
        raised({ progam = "sh" }, "progam")
        raised("sh", "expected a table")
        raised({ program = 7 }, "program")
        raised({ program = "sh", args = "-c" }, "")
        raised({ program = "sh", args = { 1 } }, "args")
        raised({ program = "sh", env = { A = 1 } }, "env")
        raised({ program = "sh", env = { "A=1" } }, "")
        raised({ program = "sh", cols = 1.5 }, "cols")
        raised({ program = "sh", cols = "80" }, "cols")
        raised({ program = "sh", rows = -1 }, "rows")
        raised({ program = "sh", rows = 1e9 }, "rows")
        raised({ program = function() end }, "program")
        raised({ program = buffer.create(2) }, "program")
        local cycle = {}
        cycle.env = cycle
        raised(cycle, "env")
    "#);
}

// ---------------------------------------------------------------------------
// closing, collection and the end of the state
// ---------------------------------------------------------------------------

#[test]
fn a_closed_terminal_ends_reads_refuses_writes_and_has_ended_its_process() {
    let pid: u32 = run(r#"
        local pty = stays()
        local pid = pty:process_id()
        pty:close()

        local again, again_err = pty:read()
        assert(again == nil and again_err == nil)
        local written, write_err = pty:write("x")
        assert(written == nil and write_err.kind == "closed", tostring(write_err))
        assert(tostring(write_err) == "portable_pty.Pty:write: closed: the terminal is closed", tostring(write_err))
        local empty, empty_err = pty:write("")
        assert(empty == nil and empty_err.kind == "closed")
        local resized, resize_err = pty:resize(10, 10)
        assert(resized == nil and resize_err.kind == "closed", tostring(resize_err))
        assert(resize_err.op == "portable_pty.Pty:resize")
        assert(pty:process_id() == nil)

        -- none of these does anything now, and none fails
        pty:kill()
        pty:close()
        local status = check(pty:wait())
        assert(status.success == false)
        return pid
    "#);
    assert!(!alive(pid), "wait() returned, so the process was reaped");
}

#[test]
fn a_handle_that_is_collected_ends_its_process() {
    let lua = engine(&[]);
    let pid: u32 = run_in(
        &lua,
        r#"
        local pty = stays()
        return pty:process_id()
        "#,
    );
    assert!(alive(pid));
    // the script is over and kept nothing: the handle is garbage
    lua.gc_collect().expect("collect");
    lua.gc_collect().expect("collect");
    gone(pid);
}

#[test]
fn a_terminal_stops_with_the_state_that_opened_it() {
    let lua = engine(&[]);
    let pid: u32 = run_in(
        &lua,
        r#"
        -- kept in a global: the script still holds the terminal
        held = stays()
        return held:process_id()
        "#,
    );
    assert!(alive(pid));
    drop(lua);
    gone(pid);
}

/// The reader of a silent process sits in a read the operating system does not interrupt. Closing the state does not
/// wait for it.
#[test]
fn a_reader_blocked_in_the_operating_system_does_not_hold_the_state() {
    let lua = engine(&[]);
    let pid: u32 = run_in(
        &lua,
        r#"
        -- it ignores the hangup and says nothing: the reader waits in its read until the process is killed
        held = sh('trap "" HUP; echo ready; exec sleep 1000')
        read_until(held, "ready")
        return held:process_id()
        "#,
    );
    let started = Instant::now();
    drop(lua);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "closing the state waited for the terminal: {:?}",
        started.elapsed()
    );
    // and the process is ended all the same, by the thread that owns it
    gone(pid);
}

#[test]
fn no_call_panics_on_hostile_input() {
    let (): () = run(r#"
        local pty = stays()
        -- a size out of range is an error, and what is not a whole number of that width is raised
        for _, max in { 0, 65537, 2 ^ 32 - 1 } do
            local output, err = pty:read(max)
            assert(output == nil and err.kind == "invalid_input", tostring(max))
        end
        for _, max in { -1, 1.5, 0 / 0, math.huge, 2 ^ 32 } do
            assert(pcall(pty.read, pty, max) == false, tostring(max))
        end
        for _, size in { { 0, 80 }, { 24, 0 }, { 40000, 80 }, { 24, 65535 } } do
            local resized, err = pty:resize(size[1], size[2])
            assert(resized == nil and err.kind == "invalid_input")
            assert(string.find(err.reason, "a whole number from 1 to 32767", 1, true), err.reason)
        end
        for _, size in { { -1, -1 }, { 0 / 0, 80 }, { 24, math.huge }, { 1.5, 80 }, { 24, 65536 } } do
            assert(pcall(pty.resize, pty, size[1], size[2]) == false)
        end
        -- wrong types are raised, as everywhere
        assert(pcall(pty.resize, pty, "a", {}) == false)
        assert(pcall(pty.resize, pty, 24) == false)
        assert(pcall(pty.write, pty, {}) == false)
        assert(pcall(pty.write, pty) == false)
        assert(pcall(pty.read, {}) == false)
        -- a write past the limit is refused whole, and input need not be text
        local big, big_err = pty:write(string.rep("x", 1024 * 1024 + 1))
        assert(big == nil and big_err.kind == "invalid_input")
        assert(pty:write("\0\255\254 not text\n"))
        pty:close()
    "#);
}

#[test]
fn writing_to_a_terminal_whose_process_is_gone_is_an_io_error_or_taken_by_the_terminal() {
    // The terminal's own end still takes input after the process has ended, or refuses it with `io`: either is an
    // honest answer, and neither hangs or panics.
    let (): () = run(r#"
        local pty = sh("exit 0")
        check(pty:wait())
        read_all(pty)
        local written, err = pty:write("late\n")
        assert(written == true or (written == nil and err.kind == "io"), tostring(err))
        pty:close()
    "#);
}

#[test]
fn a_path_need_not_be_utf8() {
    let (kind, wrote_nothing): (String, bool) = run(r#"
        local pty, err = portable_pty.spawn_command({ program = "/nowhere/\255\254", cwd = "/" })
        local shell = stays()
        local nothing = shell:write("")
        shell:close()
        return err.kind, nothing == true
    "#);
    assert_eq!((kind.as_str(), wrote_nothing), ("spawn", true));
}

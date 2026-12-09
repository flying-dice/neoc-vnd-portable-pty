//! The executable spec: the Gherkin features in `features/`, plus the standard ones neoc-module-spec ships (require,
//! types, performance), run against the built module as a black box by the neoc module kit (`neoc-kit spec`).
//!
//! A scenario that needs more than one call runs a Luau script (`When I run the Luau script:`, a docstring) that
//! returns the facts the Then step checks, in Luau (`I get the value ...`). Every command it starts is `sh` or what
//! every Unix has beside it, started on a terminal of the script's own; nothing here reaches the network.

use std::time::{Duration, Instant};

use cucumber::gherkin::Step;
use cucumber::{then, when};
use neoc_module_spec::Spec;

/// What every script starts with, as Luau the script's own text follows: reads that go on until the output holds
/// `needle` or to its end, and the commands the scenarios share.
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
    local pty = sh("echo ready; cat; exit 3")
    read_until(pty, "ready")
    return pty
end
"#;

/// A scenario's script: the prelude, then the docstring, as the call of the scenario (its result is the call's).
#[when(regex = r"^I run the Luau script:$")]
fn script(world: &mut Spec, step: &Step) {
    let body = step.docstring.as_deref().expect("the step has a script");
    world.call = Some(format!("(function()\n{PRELUDE}\n{body}\nend)()"));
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

#[then(regex = r"^the process the script reports is gone$")]
fn process_is_gone(world: &mut Spec) {
    let pid = world.value_text();
    let pid: u32 = pid
        .parse()
        .unwrap_or_else(|_| panic!("the script returns a process id, not {pid:?}"));
    let started = Instant::now();
    while alive(pid) {
        assert!(
            started.elapsed() < Duration::from_secs(30),
            "the process {pid} is still running after the script ended"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn main() {
    neoc_module_spec::run(env!("CARGO_MANIFEST_DIR"));
}

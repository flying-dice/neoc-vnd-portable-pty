//! Unit benches: instructions per call of the module's own functions, counted by callgrind (gungraun), with Luau
//! embedded. Deterministic where the call is (a refused call, a read of bytes already buffered), so a change of 1%
//! shows; a call that starts a process counts the module's side of it only (callgrind follows this process, not the
//! program it starts). The neoc module kit runs them (`kit units`, and `-- --save-baseline=NAME` /
//! `-- --baseline=NAME` to compare).
//!
//! Each bench builds its Lua state, its terminals and its input in a setup that is not counted, and returns the state,
//! so that dropping it is not counted either.

use std::hint::black_box;
use std::time::Duration;

use gungraun::prelude::*;
use neoc_module::mlua::prelude::*;

/// A Lua state as neoc sets one up, and the module's table in it.
fn module() -> (Lua, LuaTable) {
    let lua = neoc_module::testing::lua();
    let exports = portable_pty::portable_pty(&lua).unwrap();
    (lua, exports)
}

/// `spawn_command` and the options it is called with, a table built from a Luau expression.
fn spawning(options: &str) -> (Lua, LuaFunction, LuaTable) {
    let (lua, exports) = module();
    let options: LuaTable = lua.load(format!("return {options}")).eval().unwrap();
    (lua, exports.get("spawn_command").unwrap(), options)
}

/// A terminal on `/bin/sh -c script`, and its method `name`.
fn terminal(script: &str, name: &str) -> (Lua, LuaAnyUserData, LuaFunction) {
    let (lua, exports) = module();
    let spawn: LuaFunction = exports.get("spawn_command").unwrap();
    let options: LuaTable = lua
        .load(format!(
            "return {{ program = '/bin/sh', args = {{ '-c', {script:?} }} }}"
        ))
        .eval()
        .unwrap();
    let pty: LuaAnyUserData = spawn.call(options).unwrap();
    let method = pty.get(name).unwrap();
    (lua, pty, method)
}

/// A terminal whose process has written 64 KiB and ended, with the output waiting in the module's buffer.
fn buffered() -> (Lua, LuaAnyUserData, LuaFunction) {
    let (lua, pty, read) = terminal("head -c 65536 /dev/zero", "read");
    // the reader thread has the bytes in the buffer a moment after the process ends
    std::thread::sleep(Duration::from_millis(300));
    (lua, pty, read)
}

/// A terminal on a process that reads its input and throws it away.
fn listening() -> (Lua, LuaAnyUserData, LuaFunction, LuaString) {
    let (lua, pty, write) = terminal("stty raw -echo; cat > /dev/null", "write");
    let text = lua.create_string("x".repeat(1024)).unwrap();
    (lua, pty, write, text)
}

// spawn_command refusing what no command is: the options read and checked, nothing started.
#[library_benchmark]
#[bench::refused(args = ("{ program = '' }"), setup = spawning)]
#[bench::refused_arguments(args = ("{ args = { '-l' } }"), setup = spawning)]
fn refuse((lua, spawn, options): (Lua, LuaFunction, LuaTable)) -> (Lua, LuaMultiValue) {
    let result: LuaMultiValue = black_box(&spawn).call(black_box(options)).unwrap();
    (lua, result)
}

// spawn_command starting a program that ends at once: the module's side of opening a terminal and a process.
#[library_benchmark]
#[bench::start(args = ("{ program = '/bin/true' }"), setup = spawning)]
fn start((lua, spawn, options): (Lua, LuaFunction, LuaTable)) -> (Lua, LuaAnyUserData) {
    let pty: LuaAnyUserData = black_box(&spawn).call(black_box(options)).unwrap();
    (lua, pty)
}

// read: up to 1000 of the bytes waiting in the buffer.
#[library_benchmark]
#[bench::buffered(setup = buffered)]
fn read((lua, pty, read): (Lua, LuaAnyUserData, LuaFunction)) -> (Lua, LuaAnyUserData, LuaValue) {
    let bytes: LuaValue = black_box(&read).call((black_box(&pty), 1000)).unwrap();
    (lua, pty, bytes)
}

// write: 1 KiB to a process that reads it.
#[library_benchmark]
#[bench::kib(setup = listening)]
fn write(
    (lua, pty, write, text): (Lua, LuaAnyUserData, LuaFunction, LuaString),
) -> (Lua, LuaAnyUserData, LuaValue) {
    let written: LuaValue = black_box(&write)
        .call((black_box(&pty), black_box(text)))
        .unwrap();
    (lua, pty, written)
}

// The crate alone, opening a pseudo-terminal pair: the floor `start` can approach.
#[library_benchmark]
#[bench::openpty()]
fn openpty_only() -> pty::PtyPair {
    pty::native_pty_system()
        .openpty(black_box(pty::PtySize::default()))
        .unwrap()
}

library_benchmark_group!(
    name = units,
    benchmarks = [refuse, start, read, write, openpty_only]
);
main!(library_benchmark_groups = units);

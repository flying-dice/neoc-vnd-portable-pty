# portable_pty for neoc

[![Live CI status](https://github.com/flying-dice/neoc-vnd-portable-pty/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/flying-dice/neoc-vnd-portable-pty/actions/workflows/ci.yml)

<a href="https://github.com/flying-dice/neoc-vnd-portable-pty/actions/workflows/ci.yml">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/flying-dice/neoc-vnd-portable-pty/metrics/dashboard.dark.svg">
    <img alt="Module health dashboard: feature coverage, unit coverage and benchmark history. See CI for details." src="https://raw.githubusercontent.com/flying-dice/neoc-vnd-portable-pty/metrics/dashboard.light.svg" width="420">
  </picture>
</a>

Feature coverage measures Rust source lines executed through the Gherkin `.feature` files against the instrumented module; unit coverage measures the same source lines independently through Rust unit tests. Performance shows this module's measured execution times. The dashboard is read from the repository's dedicated `metrics` branch, which the shared native-module CI workflow updates after each push or manual run on `main`; a measurement that CI could not collect is shown as unavailable. The CI badge above is live.

Pseudo-terminals as a native [neoc](https://github.com/flying-dice/neoc) module, over the
[`portable-pty`](https://crates.io/crates/portable-pty) crate (the terminal layer of WezTerm): open a terminal, start a
command on it, type to it, resize it, read what it writes and learn how it ended. It ships as a shared library (`.so`,
`.dylib` on macOS) that a script requires through a Luau alias and that is granted by its library name,
`portable_pty`. It is the `vnd:portable_pty` module of earlier neoc releases, whose source is recoverable from this
repository's history ([Recovered from history](#recovered-from-history)): the same `spawn_command`, the same `Pty`
handle and the same typed errors.

It follows the [native-module template](https://github.com/flying-dice/neoc-module-template): its layout, pins and CI,
with its own API. The old `_legacy/` folder is gone from the current tree.

## Get the library

Each release has one archive per machine, with a `.sha256` next to it. Download it once per machine, into a `native/`
folder in your project. **No release of this native module exists yet**; the first will be `v0.1.0` (see
[Releasing](#releasing)), and the commands below name it. Windows has no build, because native modules are not
supported there.

| machine | `t` | `e` |
|---|---|---|
| Linux x86-64 | `x86_64-unknown-linux-gnu` | `so` |
| Linux arm64 | `aarch64-unknown-linux-gnu` | `so` |
| macOS arm64 | `aarch64-apple-darwin` | `dylib` |
| macOS x86-64 | `x86_64-apple-darwin` | `dylib` |

```sh
v=0.1.0 t=x86_64-unknown-linux-gnu e=so   # your machine's row
a=neoc-portable_pty-$v-$t.tar.gz
u=https://github.com/flying-dice/neoc-vnd-portable-pty/releases/download/v$v
curl -fsSLO "$u/$a" && curl -fsSLO "$u/$a.sha256" && shasum -a 256 -c "$a.sha256" &&
  mkdir -p native && tar xzf "$a" -C native "neoc-portable_pty.$e" "types/portable_pty.d.luau" &&
  mv "native/neoc-portable_pty.$e" "native/portable_pty.$e" && rm "$a" "$a.sha256"
```

Nothing is unpacked unless both downloads succeed and `shasum` prints `OK`. Alias the library in your project's
`.luaurc` (`{ "aliases": { "portable_pty": "./native/portable_pty" } }`), require it as `require("@portable_pty")`, and
grant it by its library name, in the project's `neoc.json` (`{ "allow": ["portable_pty"] }`) or on the command line:
`neoc run --allow portable_pty main.luau`. The older bare-name lookup (`require("portable_pty")` with `LUA_CPATH`) still
works in v0.3.2 but is deprecated and retired after it. Don't commit `native/`. Native modules aren't supported on
Windows. [NeoC's native-modules guide for v0.3.2](https://github.com/flying-dice/neoc/blob/v0.3.2/_docs/native-modules/neoc.md)
has the rest.

**What the grant means.** A native library has the process's full power: a script that holds `portable_pty` starts
processes as the user neoc runs as, with that user's environment, and can do whatever that user can (the legacy module
said the same of `vnd:portable_pty`). The module has no allow-list of programs of its own. Give the grant only to the
apps that need a terminal, and trust where the file came from (the `.sha256` checks the archive against its download,
not its publisher).

The archive's declarations, now at `native/types/portable_pty.d.luau`, declare `require("portable_pty")` only, so
luau-lsp rejects `require("@portable_pty")` with them as they are. Leave that file as it is and give luau-lsp a copy
that also accepts the alias, in place of it:

```sh
awk '{ print } $0 == "declare require: ((path: \"portable_pty\") -> portable_pty)" { printf "\t& ((path: \"@portable_pty\") -> portable_pty)\n" }' \
  native/types/portable_pty.d.luau > portable_pty.alias.d.luau
```

## Use it

```lua
local portable_pty = require("@portable_pty")

-- one command, on a terminal of 24 rows by 80 columns (the defaults)
local pty = assert(portable_pty.spawn_command({ program = "ls", args = { "-l" }, cwd = "/tmp" }))
local seen = ""
while true do
    local bytes, err = pty:read()
    assert(err == nil, tostring(err))
    if bytes == nil then
        break -- the end of the output
    end
    seen ..= bytes
end
local status = assert(pty:wait())
print(status.exit_code, #seen)
pty:close()
```

```
portable_pty.spawn_command(opts?)  -> Pty | nil, error
pty:read(max?)                     -> bytes | nil          (nil, nil: the end of the output)
pty:write(data)                    -> true | nil, error    (a string or a buffer)
pty:resize(rows, cols)             -> true | nil, error
pty:process_id()                   -> number | nil
pty:wait()                         -> { exit_code, signal, success } | nil, error
pty:kill()                         -> ()
pty:close()                        -> ()
```

- **Options** of `spawn_command`: `program` (a path, or a name looked up in `PATH`; the user's default login shell
  when absent), `args` (at most 1024; they need `program`), `cwd` (the user's home directory when absent; one that is
  not a directory is a `spawn` error, not the home directory), `env` (added to the process's environment, at most 1024),
  `rows` and `cols` (1 to 32767, 24 by 80 by default). A misspelt or mistyped option is raised with its place
  (`portable_pty.spawn_command: argument #1 'opts'`); what a type cannot say (an empty program, a NUL byte, too many
  arguments, a size of 0) is `invalid_input`. `program` and `cwd` are byte strings: they need not be UTF-8.
- **Errors** are `{ kind, message, op, reason }`, and `tostring(err)` is `portable_pty.spawn_command: <kind>: <message>`.
  Kinds: `invalid_input`, `spawn`, `closed`, `io`, `other`. The kind is stable; `reason` is the crate's or the operating
  system's wording, for a log.
- **Status** `signal` is the operating system's wording for the signal that ended the process, so it differs between
  systems (a killed process is `Killed` on Linux and `Killed: 9` on macOS); test `signal ~= nil`, not its text.
- **Output** is the bytes a terminal receives: the process's text with its escape sequences, and a read may end in the
  middle of a character. A read returns at most 64 KiB (`max`, 1 to 65536); a write takes at most 1 MiB; at most 256 KiB
  of output wait for the script, and a process that writes more waits until they are read.
- **Ending.** `kill()` hangs the process up (`SIGHUP`) and kills it (`SIGKILL`) a quarter of a second later if it still
  runs; it returns at once and `wait()` says when the process is gone. `close()` does that and lets go of the terminal:
  every `read` returns `nil`, `write` and `resize` fail with `closed`, and `wait()` still says how the process ended.
  A handle that is collected, and one the script still holds when its state closes, are closed.

### What a native module cannot do: calls block

The linked `vnd:portable_pty` ran `read`, `write`, `wait` and `spawn_command` as async calls that let other tasks of the
script run. A native module has no mlua `async` (module mode refuses it), so this port **blocks the script**:

- `read` blocks until the process has written something or its output has ended; a process that stays silent keeps a
  read waiting. There is no read with a timeout.
- `write` blocks until the terminal has taken the bytes: a process that does not read its input makes the script wait,
  and it can deadlock with a process that is itself waiting for the script to read its output once more than 256 KiB of
  output is waiting.
- `wait` blocks until the process has ended.
- Other coroutines of the script do not run meanwhile.

The process runs, and its output is collected, on threads of the terminal (`neoc-pty-read` and `neoc-pty-child`), so a
process is never slowed by the script being busy. Nothing in the module starts a runtime: the crate's own reads and
waits are blocking and the module uses plain threads for them, so there is no async runtime to share. A script that must
not wait for ever starts a command that ends (`timeout 5 cmd`) or ends the process with `kill()` first.

The linked module also ended a terminal when its engine shut down (`Life`). A native module has no such hook: what is
still open when the script's Lua state closes is collected with it (the process is ended and reaped, for at most five
seconds), and when neoc itself exits the kernel hangs up the terminals of the processes that are left.

### Not ported

**Windows.** The linked module had a ConPTY pseudo-console for Windows (its output ended with the process, the first
output was a cursor-position question to answer, and so on). Native modules are not supported on Windows in neoc
v0.3.2, so none of that is here: this module builds and runs on Linux and macOS. The Windows code is in history
([Recovered from history](#recovered-from-history)).

## Migrating from `vnd:portable_pty`

A script that used the linked module changes in four places:

1. `require("vnd:portable_pty")` becomes `require("@portable_pty")`, through the alias in `.luaurc` shown above.
2. The grant: the linked module was a built-in; the native one is granted by its library name, `--allow portable_pty`
   (or `{ "allow": ["portable_pty"] }` in `neoc.json`), never `--allow @portable_pty`.
3. The library must be on the machine (Get the library, above).
4. Calls block (above): code that relied on other tasks running while a `read` waited must read in the order it needs, or
   start the reader and the writer in separate processes.

The call names, the options, the `Pty` methods, the results and the error kinds are those of the linked module.
Error text starts with `portable_pty.` where it started with `vnd:portable_pty.`.

## Develop

The official checks run in the NeoC v0.3.2 module kit, from the repository root; CI runs them (doctor, the spec with
the bench, both coverage gates, the unit benches on Linux, and the spec on macOS). Each command builds what it tests
and writes reports to `bench/out/`. These are the commands; this README does not report their results:

```sh
kit() { docker run --rm -v "$PWD:/work" -v neoc-kit-cache:/cache ghcr.io/flying-dice/neoc-module-kit:0.3.2 "$@"; }
kit doctor --strict             # the pins and the DRY rules; builds nothing
kit lint                        # rustfmt's default style and clippy -D warnings
kit spec --no-bench             # quick local path: build, then every feature; needs no Lute
kit spec --coverage --no-bench  # feature coverage: the percentage of src/ lines, through the features alone
kit coverage-units              # unit coverage: the percentage of src/ lines, through the unit tests alone
kit units                       # instructions per call (the unit benches)
```

The checks start real `sh` processes on real terminals (a terminal needs `/dev/ptmx`, which a Docker container has) and
touch no network and nothing outside their own temporary folders. `NEOC_REGENERATE=1 cargo test --lib
--no-default-features` rewrites `types/` after an API change, and `cargo fmt` formats in the style `lint` checks.

**The bench needs a Lute.** Plain `kit spec` also benches against the reference, which Lute v1.0.0 launches
(`@lute/process`), and fails without it: the kit image does not embed that Lute, and the kit never looks for one on
`PATH`. It wants the pinned release binary, named by `LUTE`; mount it read-only, as the hosted CI does after checking its
digests (the reference is reported NOT MEASURED on linux/arm64, where Lute's published binary is unoptimised and the kit
refuses it):

```sh
docker run --rm -v "$PWD:/work" -v neoc-kit-cache:/cache -v "/path/to/lute:/usr/local/bin/lute:ro" \
  -e LUTE=/usr/local/bin/lute ghcr.io/flying-dice/neoc-module-kit:0.3.2 spec
```

**What the bench measures, and what it does not.** Lute has no pseudo-terminal library, so the reference is util-linux's
`script` (2.38.1 in the kit image, `/usr/bin/script`), a real PTY command, launched through Lute's `@lute/process`
(`bench/bench.lute.luau`); Lute itself only launches it and runs on pipes. Both sides run the same
`/bin/sh -c <script>` on a pseudo-terminal and report its whole output and exit code, and `bench/kit.toml` gates three
workloads: `run_small` (15 bytes of output), `run_large` (1 MiB) and `exit_code`. This module's side runs them through
`require("portable_pty")` under neoc; both sides are pinned to one CPU. Each side must return the same exit code and
the exact output (`bench/workloads.lua`'s `verdict`); a wrong status or wrong bytes is an error, not a slow result.
The terminal's line discipline writes `\r\n` for `\n`, so this module's reads must be exactly those bytes. Lute's process
library turns `\r\n` into `\n` in any output it collects, so for the reference the timed result is the command's own
output, and an untimed check runs the same `script` command once more through `od` to prove the terminal wrote
`\r\n`.

The numbers measure what each side costs for the same task, wrapper included, not the PTY layer alone. The reference's
timed call is `timeout`, then `script`, then the command, launched from Lute, so it carries those extra process starts
(and `script`'s own copy loop); this module's side carries its two threads and the call's own work. Neither is a
minimal PTY, and timings on a shared or busy host fluctuate between runs (the kit takes several trials, and the
gate ratios in `bench/kit.toml` leave headroom for it). A ratio from a local run is a snapshot of that machine; the
dashboard (above) shows only the NeoC module's median timing history; the comparative ratios are in the CI report
(`bench.md`), and this README does not repeat them.
`interactive_echo` (start a process, type 2 KiB to it and read it back) is the one thing only a terminal does and
the reference cannot offer: `script` reads its own stdin, and a Lute process has none to write. It is timed and
reported as unavailable for the reference, not gated. `benches/units.rs` counts the instructions of the module's own
calls (two refusals that start nothing, a start, a read of buffered output, a write) beside the crate's `openpty`
alone, the floor a start can approach.

## NeoC version

This module builds against NeoC v0.3.2, pinned in four places that the kit refuses to see differ: `neoc-module` and
`neoc-module-spec` in `Cargo.toml` (`tag = "v0.3.2"`, locked in `Cargo.lock`), `ci.yml` (`native-module-ci.yml@v0.3.2`
with `neoc: 0.3.2`), `release.yml` (`native-module-release.yml@v0.3.2` with `neoc: 0.3.2`) and the kit image (`:0.3.2`,
above). To move to a newer NeoC, change all of them together and run `cargo update -p neoc-module -p
neoc-module-spec`, then regenerate the declarations and run every check.

## Releasing

A release builds for Linux x86-64 and arm64 and macOS arm64 and x86-64 (the targets of the reusable release workflow),
which attaches `neoc-portable_pty-<version>-<target>.tar.gz` and its `.sha256` to the `v<version>` release. This
repository has published no release, so there are no older assets to carry over; if a release or tag is ever created it
is never moved or deleted, and a new version is a new tag. `version` in `Cargo.toml` is `0.1.0`, the first native
release: tag `v0.1.0` after CI is green on `main`. Running `release.yml` by hand against `main` (workflow dispatch) is a
packaging rehearsal that builds and checks the archives and publishes nothing; it publishes only on a tag.

## Recovered from history

The crate as the NeoC monorepo pinned it is in this repository's history: commit
[`fc3e058b59f41f21f1ce491794e3b415f044ef18`](https://github.com/flying-dice/neoc-vnd-portable-pty/tree/fc3e058b59f41f21f1ce491794e3b415f044ef18)
("Add standalone repository CI for vnd:portable_pty"). Commit `750a7db` ("Move everything into `_legacy`") moved its
seven files unchanged (`git diff -M --stat fc3e058 750a7db` shows seven renames and no content change); the current tree
no longer holds `_legacy/`, and every old file stays recoverable:

```sh
git show fc3e058b59f41f21f1ce491794e3b415f044ef18:src/terminal.rs     # any path of that commit
git ls-tree -r --name-only fc3e058b59f41f21f1ce491794e3b415f044ef18   # all of them
```

The port started from it: that commit's `src/lib.rs` is [`src/lib.rs`](src/lib.rs) (the API types and the `Pty`
object), its `src/options.rs` is [`src/options.rs`](src/options.rs) (with the checks it took from NeoC's
`command_options`), its `src/terminal.rs` is [`src/terminal.rs`](src/terminal.rs) (the Windows branches dropped, the
async queue for writes replaced by a write on the caller), the byte buffer it took from NeoC's `byte_stream` is
[`src/stream.rs`](src/stream.rs) (blocking, over a mutex and condition variables instead of tokio), and its
`src/tests.rs` is the scripts of [`src/lib_tests.rs`](src/lib_tests.rs).

## Licence

MIT or Apache-2.0, at your option, as NeoC: [LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE).

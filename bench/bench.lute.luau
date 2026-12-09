-- portable_pty's reference: the same commands as bench.lua, on a pseudo-terminal, through util-linux's `script`
-- (/usr/bin/script, which the kit image carries), launched by Lute's own process library (`@lute/process`). The
-- reference is that util-linux PTY command, invoked via Lute: `script` allocates the pseudo-terminal, runs the command
-- on it, and writes what the terminal wrote to its stdout, which Lute collects with the exit code (`-e` makes `script`
-- exit with the command's). Lute itself runs pipes; it is only the launcher here.
--
-- Pinned and bounded: absolute paths; /usr/bin/timeout ends a run that does not finish (a Lute process cannot be
-- killed); the typescript is /dev/null, so no file is kept; SHELL=/bin/sh makes `script` run the command through
-- `/bin/sh -c <script>`, as bench.lua does. Nothing is added to the command: no filter, no wait, no second run of it in
-- the timed call.
--
-- Lute's process library hands back a child's output with "\r\n" turned into "\n", so the timed result cannot show the
-- terminal's "\r\n". The check (after the timing, never timed) proves it for the command that writes a "\n": it runs
-- the same `script` command once more and reads its bytes through od, which must be the terminal's bytes exactly.
-- Lute hands a script its arguments through @lute/process, so the script passes them to the harness (the kit's
-- runtime=lute among them). `interactive_echo` is not offered: `script` takes its input from its own stdin, and a Lute
-- process takes none to write.
local harness = require("./harness")
local workloads = require("./workloads")
local process = require("@lute/process")

local TIMEOUT = "30"
local PINNED = { SHELL = "/bin/sh" }

-- util-linux's `script`, quiet (-q), exiting with the command's status (-e), running the workload script, its
-- typescript /dev/null; ended after TIMEOUT seconds (and killed five after that).
local function terminal_command(script: string): { string }
	return { "/usr/bin/timeout", "-k", "5", TIMEOUT, "/usr/bin/script", "-q", "-e", "-c", script, "/dev/null" }
end

-- The same command, its output read through od (-An: no offsets, -v: no folding, -tx1: one hex byte at a time): the
-- bytes the terminal wrote, exactly. The command goes in through the environment, so no quoting alters it.
local function wire_hex(command): string
	local result = process.run({
		"/bin/sh",
		"-c",
		"/usr/bin/timeout -k 5 " .. TIMEOUT .. " /usr/bin/script -q -e -c \"$PTY_BENCH_SCRIPT\" /dev/null"
			.. " | /usr/bin/od -An -v -tx1",
	}, { env = { SHELL = PINNED.SHELL, PTY_BENCH_SCRIPT = command.script } })
	if result.exitcode ~= 0 then
		error(string.format("%s: the wire probe exited %s", command.name, tostring(result.exitcode)), 0)
	end
	return (string.gsub(result.stdout, "%s", ""))
end

local operations = {}
for _, command in workloads.commands() do
	table.insert(operations, {
		name = command.name,
		fn = function()
			return process.run(terminal_command(command.script), { env = PINNED })
		end,
		check = function(result)
			local verdict = workloads.verdict(command, result.stdout, result.exitcode, false)
			if string.find(command.expected, "\n", 1, true) then
				local seen = wire_hex(command)
				if seen ~= workloads.wire_hex(command) then
					error(string.format("%s: the terminal did not write the bytes it must (%s)", command.name, seen), 0)
				end
			end
			return verdict
		end,
	})
end
table.insert(operations, { name = "interactive_echo" })
harness.run(operations, process.args)

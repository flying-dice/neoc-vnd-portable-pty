-- The commands portable_pty is measured with, defined once. Plain Luau that runs unchanged under neoc and under Lute:
-- bench.lua times them through this module's pseudo-terminal, bench.lute.luau through util-linux's `script`, the
-- reference PTY command, which Lute launches (`@lute/process`) and which allocates a pseudo-terminal for the command.
--
-- Both sides run the same `/bin/sh -c <script>` on a pseudo-terminal and report its whole output and exit code. The
-- terminal's line discipline writes "\r\n" for each "\n" the command writes, and nothing else changes the bytes: the
-- scripts write no "\n" but where it is marked, and nothing is typed.
local workloads = {}

-- Small enough that the cost of a call shows (almost all of it is starting the process), large enough that the cost
-- per byte does.
workloads.sizes = { small = 15, large = 1024 * 1024 }

-- The operations both sides run: a name, the shell script, the exit code it ends with and the output it writes.
function workloads.commands()
	local sizes = workloads.sizes
	return {
		{
			name = "run_small",
			script = "printf 'neoc-pty-bench\\n'",
			code = 0,
			expected = "neoc-pty-bench\n",
		},
		{
			name = "run_large",
			script = string.format("head -c %d /dev/zero | tr '\\0' x", sizes.large),
			code = 0,
			expected = string.rep("x", sizes.large),
		},
		{ name = "exit_code", script = "exit 3", code = 3, expected = "" },
	}
end

-- What a terminal puts on the wire for the command's output: each "\n" as "\r\n".
function workloads.wire(command): string
	return (string.gsub(command.expected, "\n", "\r\n"))
end

-- What a side reports for a command's result, identical on every side that ran it right: the harness compares the text
-- of both sides. A result that is not right (another exit code, other bytes) is an error here, so that two sides that
-- are both wrong can never agree on the text. `exact` is the output as the side received it, byte for byte, and no "\r"
-- is stripped from it: this module's reads are the raw terminal bytes, so they must be `workloads.wire`. Lute's
-- process library hands back a child's output with "\r\n" already turned into "\n" (it does it to any output, a pipe's
-- too), so the reference side passes `exact = false`, its output must be the command's own output, and it proves the
-- terminal wrote "\r\n" with `workloads.wire_hex` instead.
function workloads.verdict(command, output: string, code: number, exact: boolean): string
	if code ~= command.code then
		error(string.format("%s: expected exit code %d, got %s", command.name, command.code, tostring(code)), 2)
	end
	local want = if exact then workloads.wire(command) else command.expected
	if output ~= want then
		error(string.format("%s: the output is not what the command writes (%d bytes)", command.name, #output), 2)
	end
	return string.format("%s:%d:%d", command.name, code, #command.expected)
end

-- The bytes of `workloads.wire(command)` as the lowercase hex a reference side's wire probe prints (od -An -v -tx1,
-- whitespace removed), for a command that writes a "\n": the one thing its own output cannot show.
function workloads.wire_hex(command): string
	return (string.gsub(workloads.wire(command), ".", function(byte)
		return string.format("%02x", string.byte(byte))
	end))
end

-- The operation only a terminal has: type to a process and read its answer. 2 KiB, in lines the terminal's input
-- discipline takes whole.
function workloads.typed()
	return string.rep(string.rep("t", 63) .. "\n", 32)
end

return workloads

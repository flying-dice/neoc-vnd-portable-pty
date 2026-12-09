-- portable_pty's operations for the kit's bench: this module under neoc, util-linux's `script` (a command on a
-- pseudo-terminal, launched by Lute's `@lute/process`) under Lute (bench.lute.luau). Both run the commands of
-- workloads.lua on a pseudo-terminal and report the whole output and exit code, which the check turns into the same
-- text on both sides (here the raw terminal bytes, "\r\n" and all). `interactive_echo` is the one thing the reference
-- has no way to do (type to a process and read the answer: `script` reads its own stdin, which a Lute process has no
-- way to write), so it is timed, not compared.
local harness = require("harness")
local workloads = require("workloads")
local portable_pty = require("portable_pty")

local function run(script)
	local pty = assert(portable_pty.spawn_command({ program = "/bin/sh", args = { "-c", script } }))
	local parts = {}
	while true do
		local bytes, err = pty:read()
		assert(err == nil, tostring(err))
		if bytes == nil then
			break
		end
		table.insert(parts, bytes)
	end
	local status = assert(pty:wait())
	pty:close()
	return { output = table.concat(parts), code = status.exit_code }
end

local operations = {}
for _, command in workloads.commands() do
	table.insert(operations, {
		name = command.name,
		fn = function()
			return run(command.script)
		end,
		check = function(result)
			return workloads.verdict(command, result.output, result.code, true)
		end,
	})
end

local typed = workloads.typed()
table.insert(operations, {
	name = "interactive_echo",
	fn = function()
		local pty = assert(
			portable_pty.spawn_command({ program = "/bin/sh", args = { "-c", "stty raw -echo; echo ready; cat" } })
		)
		local seen = ""
		while not string.find(seen, "ready", 1, true) do
			seen ..= assert(pty:read())
		end
		assert(pty:write(typed))
		seen = ""
		while #seen < #typed do
			seen ..= assert(pty:read())
		end
		pty:close()
		return seen
	end,
	check = function(seen)
		return if seen == typed then "echoed" else error("the echo is not what was typed")
	end,
})
harness.run(operations)

Feature: Sessions that any VM can reach by id
  As an app served from several VMs of one process
  I want a terminal I can open, poll without waiting, and find again by id
  So that a request on any VM can drive the same shell

  Scenario: A session is found by id, polled without waiting and closed
    When I run the Luau script:
      """
      local portable_pty = require("@portable_pty")
      local id = assert(portable_pty.open({ program = "/bin/sh" }))
      local pty = assert(portable_pty.session(id))
      -- a silent shell does not hold the poll
      local idle = assert(pty:output(0))
      assert(pty:write("echo ok-$((20+22))\n"))
      local seen, after = "", idle.next
      local deadline = os.clock() + 5
      while not string.find(seen, "ok-42\r\n", 1, true) and os.clock() < deadline do
          local out = assert(pty:output(after))
          seen ..= out.data
          after = out.next
      end
      -- another handle for the same id sees the same output from the start
      local again = assert(portable_pty.session(id))
      local all = assert(again:output(0))
      assert(again:resize(40, 100))
      pty:close()
      return {
          saw = string.find(seen, "ok-42", 1, true) ~= nil,
          kept = string.find(all.data, "ok-42", 1, true) ~= nil,
          gone = portable_pty.session(id) == nil,
      }
      """
    Then I get the value { saw = true, kept = true, gone = true }

  Scenario: A session reports how the process ended
    When I run the Luau script:
      """
      local portable_pty = require("@portable_pty")
      local id = assert(portable_pty.open({ program = "/bin/sh", args = { "-c", "echo bye; exit 3" } }))
      local pty = assert(portable_pty.session(id))
      local out
      local deadline = os.clock() + 5
      repeat out = assert(pty:output(0)) until out.exited or os.clock() > deadline
      pty:close()
      return { exited = out.exited, code = out.exit_code, bye = string.find(out.data, "bye", 1, true) ~= nil }
      """
    Then I get the value { exited = true, code = 3, bye = true }

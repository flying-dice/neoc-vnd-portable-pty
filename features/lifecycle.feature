Feature: A terminal ends with its handle
  As a script author
  I want closing a terminal, or letting its handle go, to end the process on it
  So that a script leaves nothing running behind it

  Scenario: A closed terminal ends reads, refuses writes and has ended its process
    When I run the Luau script:
      """
      local pty = stays()
      pty:close()
      local bytes, read_err = pty:read()
      local written, write_err = pty:write("x")
      local empty, empty_err = pty:write("")
      local resized, resize_err = pty:resize(10, 10)
      local status = check(pty:wait())
      return {
          read_ends = bytes == nil and read_err == nil,
          write = write_err.kind,
          write_text = tostring(write_err),
          empty = empty_err.kind,
          resize = resize_err.kind,
          resize_op = resize_err.op,
          no_id = pty:process_id() == nil,
          ended = status.success == false,
      }
      """
    Then I get the value { read_ends = true, write = "closed", write_text = "portable_pty.Pty:write: closed: the terminal is closed", empty = "closed", resize = "closed", resize_op = "portable_pty.Pty:resize", no_id = true, ended = true }

  Scenario: Killing and closing again, or after the process ended, do nothing and fail nothing
    When I run the Luau script:
      """
      local pty = stays()
      pty:close()
      pty:kill()
      pty:close()
      return check(pty:wait()).success
      """
    Then I get the value false

  Scenario: A process that ignores the hangup is killed after a short grace
    When I run the Luau script:
      """
      local pty = sh('trap "" HUP; echo ready; exec sleep 1000')
      read_until(pty, "ready")
      pty:kill()
      local status = check(pty:wait())
      -- the system's words for SIGKILL differ: "Killed" (Linux), "Killed: 9" (the BSDs, macOS); anything else is
      -- reported as it came, so a failure shows the text
      local signal = string.lower(status.signal or "")
      if signal == "killed" or signal == "killed: 9" then
        signal = "SIGKILL"
      end
      return { signal = signal, success = status.success }
      """
    Then I get the value { signal = "SIGKILL", success = false }

  Scenario: A terminal the script still holds when it ends has its process ended
    When I run the Luau script:
      """
      held = stays()
      return held:process_id()
      """
    Then the process the script reports is gone

  Scenario: A terminal the script still holds when it ends has a process that ignores the hangup ended too
    When I run the Luau script:
      """
      held = sh('trap "" HUP; echo ready; exec sleep 1000')
      read_until(held, "ready")
      return held:process_id()
      """
    Then the process the script reports is gone

  Scenario: Many terminals can be opened and closed in a row
    When I run the Luau script:
      """
      local ended = 0
      for _ = 1, 25 do
          local pty = sh("printf x")
          read_all(pty)
          if check(pty:wait()).success then
              ended += 1
          end
          pty:close()
      end
      return ended
      """
    Then I get the value 25

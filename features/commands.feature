Feature: Run a command on a terminal
  As a script author
  I want to start a command on a pseudo-terminal, read what it writes and learn how it ended
  So that I can drive programs that behave differently when they are on a terminal

  Scenario Outline: A command's output and exit status are its own
    When I run the Luau script:
      """
      local pty = sh("<command>")
      local status = check(pty:wait())
      local output = read_all(pty)
      pty:close()
      return { output = output, code = status.exit_code, success = status.success }
      """
    Then I get the value { output = "<output>", code = <code>, success = <success> }

    Examples:
      | command                  | output | code | success |
      | printf 'bye'; exit 7     | bye    | 7    | false   |
      | printf 'ok'              | ok     | 0    | true    |
      | exit 255                 |        | 255  | false   |
      | printf 'a'; printf 'b'   | ab     | 0    | true    |

  Scenario: The status stays the same when asked again and after the terminal is closed
    When I run the Luau script:
      """
      local pty = sh("exit 7")
      local first = check(pty:wait())
      pty:close()
      local again = check(pty:wait())
      return { first = first.exit_code, again = again.exit_code }
      """
    Then I get the value { first = 7, again = 7 }

  Scenario: A command gets its arguments, directory and environment
    When I run the Luau script:
      """
      local pty = spawn({
          program = "sh",
          args = { "-c", 'echo "$0|$1|$NEOC_PTY_SPEC|$TERM|$(pwd -P)|end"', "zero", "arg one" },
          cwd = "/",
          env = { NEOC_PTY_SPEC = "set here", TERM = "xterm-256color" },
      })
      return (string.gsub(read_until(pty, "|end"), "[\r\n]", ""))
      """
    Then I get the value "zero|arg one|set here|xterm-256color|/|end"

  Scenario: Without a program the user's default shell is started
    When I run the Luau script:
      """
      local pty = check(portable_pty.spawn_command())
      local started = type(pty:process_id()) == "number"
      pty:kill()
      local status = check(pty:wait())
      return { started = started, ended = status.exit_code ~= nil }
      """
    Then I get the value { started = true, ended = true }

  Scenario: A process that is ended by a signal says so
    When I run the Luau script:
      """
      local pty = stays()
      pty:kill()
      local status = check(pty:wait())
      return { signalled = status.signal ~= nil, success = status.success }
      """
    Then I get the value { signalled = true, success = false }

  Scenario: A terminal has the size it was given
    When I run the Luau script:
      """
      local pty = sh("stty size", { rows = 30, cols = 100 })
      return (string.gsub(read_all(pty), "%s+$", ""))
      """
    Then I get the value "30 100"

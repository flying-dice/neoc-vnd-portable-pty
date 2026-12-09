Feature: Talk to the process on a terminal
  As a script author
  I want to type to a process, resize its terminal and read its answers
  So that I can drive an interactive program as a person would

  Scenario: What is written is the process's input and what it answers is read
    When I run the Luau script:
      """
      local pty = sh("stty -echo; echo ready; read line; echo \"got:$line\"")
      read_until(pty, "ready")
      local written = pty:write("one\n")
      local answer = read_until(pty, "got:one")
      pty:close()
      return { written = written, answered = string.find(answer, "got:one", 1, true) ~= nil }
      """
    Then I get the value { written = true, answered = true }

  Scenario: A terminal echoes what is typed as a person would see it
    When I run the Luau script:
      """
      local pty = sh("echo ready; sleep 5")
      read_until(pty, "ready")
      pty:write("typed\n")
      local seen = read_until(pty, "typed")
      pty:close()
      return string.find(seen, "typed", 1, true) ~= nil
      """
    Then I get the value true

  Scenario: The process sees a new size after a resize
    When I run the Luau script:
      """
      local pty = sh('echo ready; read line; stty size', { rows = 24, cols = 80 })
      read_until(pty, "ready")
      local resized = pty:resize(40, 100)
      pty:write("\n")
      local seen = read_until(pty, "40 100")
      pty:close()
      return { resized = resized, saw = string.find(seen, "40 100", 1, true) ~= nil }
      """
    Then I get the value { resized = true, saw = true }

  Scenario: A buffer is input as a string is
    When I run the Luau script:
      """
      local pty = sh("stty -echo; echo ready; cat")
      read_until(pty, "ready")
      pty:write(buffer.fromstring("from a buffer\n"))
      local seen = read_until(pty, "from a buffer")
      pty:close()
      return string.find(seen, "from a buffer", 1, true) ~= nil
      """
    Then I get the value true

  Scenario: Input need not be text
    When I run the Luau script:
      """
      local pty = stays()
      local written = pty:write("\0\255\254 not text\n")
      pty:close()
      return written
      """
    Then I get the value true

  Scenario: Writing nothing writes nothing
    When I run the Luau script:
      """
      local pty = stays()
      local written = pty:write("")
      pty:close()
      return written
      """
    Then I get the value true

  Scenario: The process has an id while it runs and none after it ended
    When I run the Luau script:
      """
      local pty = stays()
      local while_running = type(pty:process_id()) == "number"
      pty:kill()
      check(pty:wait())
      return { while_running = while_running, after = pty:process_id() }
      """
    Then I get the value { while_running = true }

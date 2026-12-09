Feature: Output of every size
  As a script author
  I want what a command writes, a few bytes or megabytes, to arrive whole, in reads no larger than I asked for
  So that a talkative process neither loses output nor hangs

  Scenario Outline: <bytes> bytes of output arrive whole
    When I run the Luau script:
      """
      local pty = sh("head -c <bytes> /dev/zero | tr '\\0' x")
      local total, longest = 0, 0
      while true do
        local bytes, err = pty:read()
        assert(err == nil, tostring(err))
        if not bytes then
          break
        end
        total += #bytes
        longest = math.max(longest, #bytes)
        assert(not string.find(bytes, "[^x]"), "output other than what was written")
      end
      check(pty:wait())
      pty:close()
      return { total = total, within_limit = longest <= 65536 }
      """
    Then I get the value { total = <bytes>, within_limit = true }

    Examples:
      | bytes   |
      | 1       |
      | 1024    |
      | 65536   |
      | 65537   |
      | 262144  |
      | 1048576 |
      | 3145728 |

  Scenario: A read returns no more than it was asked for
    When I run the Luau script:
      """
      local pty = sh("yes 0123456789")
      local longest, total = 0, 0
      for _ = 1, 100 do
        local output = check(pty:read(1000))
        assert(#output >= 1, "a read returns something or the end")
        longest = math.max(longest, #output)
        total += #output
      end
      pty:close()
      return { within_limit = longest <= 1000, read_something = total >= 100 }
      """
    Then I get the value { within_limit = true, read_something = true }

  Scenario: Input of the largest size a write takes is accepted
    When I run the Luau script:
      """
      local pty = sh("stty raw -echo; echo ready; cat > /dev/null")
      read_until(pty, "ready")
      local written = pty:write(string.rep("x", 1024 * 1024 - 1) .. "\n")
      pty:close()
      return written
      """
    Then I get the value true

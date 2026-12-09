Feature: Know why a terminal could not be opened or used
  As a script author
  I want to be told why a command could not be started or a call was refused, without my script crashing,
  and a mistake in how I call the library to fail loudly
  So that I can handle a missing program and fix bad code

  Scenario: A program that is not there is a spawn error
    When I call portable_pty.spawn_command({ program = "/nowhere/neoc-no-such-program" })
    Then I get nil and a message mentioning "neoc-no-such-program"

  Scenario: A program name that is not on the path is a spawn error
    When I run the Luau script:
      """
      local pty, err = portable_pty.spawn_command({ program = "neoc-no-such-program", args = { "x" } })
      return { pty = pty, kind = err.kind, said_something = err.reason ~= "" and err.reason == err.message }
      """
    Then I get the value { kind = "spawn", said_something = true }

  Scenario: A directory that is not there is a spawn error, not the home directory
    When I call portable_pty.spawn_command({ cwd = "/nowhere/neoc-no-such-directory" })
    Then I get nil and a message mentioning "/nowhere/neoc-no-such-directory"

  Scenario Outline: A spawn error has a stable kind and says which call failed
    When I run the Luau script:
      """
      local pty, err = portable_pty.spawn_command(<options>)
      return { kind = err.kind, op = err.op, text = tostring(err) == err.op .. ": " .. err.kind .. ": " .. err.message }
      """
    Then I get the value { kind = "<kind>", op = "portable_pty.spawn_command", text = true }

    Examples:
      | options                                         | kind          |
      | { program = "/nowhere/neoc-no-such-program" }   | spawn         |
      | { cwd = "/nowhere/neoc-no-such-directory" }     | spawn         |
      | { program = "" }                                | invalid_input |
      | { args = { "-l" } }                             | invalid_input |
      | { rows = 0 }                                    | invalid_input |

  Scenario Outline: What is not a command is refused before anything starts
    When I call portable_pty.spawn_command(<options>)
    Then I get nil and a message mentioning "<reason>"

    Examples:
      | options                                        | reason          |
      | { program = "" }                               | "program"       |
      | { program = "sh", args = { "a" .. string.char(0) } } | "args"    |
      | { args = { "-l" } }                            | needs "program" |
      | { cwd = "" }                                   | "cwd"           |
      | { program = "sh", env = { ["A=B"] = "1" } }    | "env"           |
      | { program = "sh", env = { A = "a" .. string.char(0) } } | NUL     |
      | { program = "sh", rows = 0 }                   | "rows"          |
      | { program = "sh", cols = 40000 }               | "cols"          |
      | { program = "a" .. string.char(0) }            | NUL             |
      | { program = "sh", args = table.create(1025, "") } | more than    |

  Scenario Outline: Options of the wrong shape are raised with their place
    When I call portable_pty.spawn_command(<options>)
    Then the call raises "<place>"

    Examples:
      | options                                  | place                                   |
      | { progam = "sh" }                        | portable_pty.spawn_command: argument #1 |
      | "sh"                                     | expected a table                        |
      | { program = 7 }                          | program                                 |
      | { program = "sh", args = { 1 } }         | args                                    |
      | { program = "sh", env = { A = 1 } }      | env                                     |
      | { program = "sh", cols = 1.5 }           | cols                                    |
      | { program = "sh", cols = "80" }          | cols                                    |
      | { program = "sh", rows = -1 }            | rows                                    |
      | { program = "sh", rows = 1e9 }           | rows                                    |
      | { program = function() end }             | program                                 |
      | { program = buffer.create(2) }           | program                                 |

  Scenario Outline: A read of a size no read has is refused or raised
    When I run the Luau script:
      """
      local pty = stays()
      local output, err = pty:read(<max>)
      pty:close()
      return { output = output, kind = err and err.kind }
      """
    Then I get the value { kind = "invalid_input" }

    Examples:
      | max        |
      | 0          |
      | 65537      |
      | 2 ^ 32 - 1 |

  Scenario Outline: A call of the wrong type is raised
    When I run the Luau script:
      """
      local pty = stays()
      local ok = pcall(function() <call> end)
      pty:close()
      return ok
      """
    Then I get the value false

    Examples:
      | call                         |
      | pty:read(-1)                 |
      | pty:read(1.5)                |
      | pty:read(0 / 0)              |
      | pty:read(math.huge)          |
      | pty:read(2 ^ 32)             |
      | pty:resize("a", {})          |
      | pty:resize(24)               |
      | pty:resize(-1, -1)           |
      | pty:resize(1.5, 80)          |
      | pty:resize(24, 65536)        |
      | pty:write({})                |
      | pty:write()                  |

  Scenario Outline: A size no terminal has is refused
    When I run the Luau script:
      """
      local pty = stays()
      local resized, err = pty:resize(<rows>, <cols>)
      pty:close()
      return { resized = resized, kind = err.kind, reason = err.reason }
      """
    Then I get the value { kind = "invalid_input", reason = "option \"<option>\" must be a whole number from 1 to 32767" }

    Examples:
      | rows  | cols | option |
      | 0     | 80   | rows   |
      | 24    | 0    | cols   |
      | 40000 | 80   | rows   |
      | 24    | 65535 | cols  |

  Scenario: A write past the limit is refused whole
    When I run the Luau script:
      """
      local pty = stays()
      local written, err = pty:write(string.rep("x", 1024 * 1024 + 1))
      pty:close()
      return { written = written, kind = err.kind }
      """
    Then I get the value { kind = "invalid_input" }

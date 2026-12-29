# Errors of a failed CI step

A failed step of `ci.yml` ends its log with its errors, one JSON object per line behind the prefix
`ci-error: `. A reader, a person's script or an AI, takes these lines first and opens the full log
above them only when they are not enough.

```text
ci-error: {"v": 1, "kind": "test", "name": "box_lane::runs", "file": "tests/box_lane.rs", "line": 2107, "message": "…", "output_line": 91}
ci-error: {"v": 1, "kind": "step", "command": "just lint", "exit": 101, "errors": 1, "omitted": 0, "output_lines": 186}
```

`scripts/ci-step.py` writes them. It is the shell of the jobs that check a change
(`defaults.run.shell`), so a new step reports its errors without doing anything.

| Field | Meaning |
| --- | --- |
| `v` | Version of this format, now 1. It changes when a field changes its meaning, not when one is added. |
| `kind` | `test`: a failed Rust test. `compile`: a rustc or Kotlin error. `build`: a Gradle failure. `timeout`: the step ran out of time. `unknown`: no known shape, `message` is the end of the output. `step`: the last line, about the step itself. |
| `name` | The test, or the compiler's error code. |
| `file`, `line` | Where the error was raised, when the output says so. |
| `message` | The whole message. A long one keeps its start and end and says how much is missing: the limit is 4,000 characters, or less when a step has more than six errors, which share 24,000. |
| `output_line` | The line of the step's output where the error starts, counted from 1. |
| `command`, `exit` | The step's last command and its exit status. |
| `errors`, `omitted` | How many errors the step had, and how many of them are not listed (the limit is 20). |
| `output_lines` | How long the step's output is. |

A log without these lines belongs to a step that was cancelled, a runner that was lost, or a step
that ran an action instead of a script. Read the log itself then.

The lines go to the log rather than to an artifact because GitHub masks secrets only in logs.

A test that checks many cases names the failed ones, with their reasons, in its panic message: the
message is what this report carries.

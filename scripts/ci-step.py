#!/usr/bin/env python3
"""Run one CI step and, when it fails, end its log with the errors in one machine-readable form.

    shell: python3 scripts/ci-step.py {0}

The step script runs as `bash -e <script>`, GitHub's default shell. Its output is printed as it is
written and its exit status is kept. After a failure the wrapper prints one line per error:

    ci-error: {"v":1,"kind":"test","name":"…","file":"…","line":12,"message":"…","output_line":345}

and one last line for the step itself:

    ci-error: {"v":1,"kind":"step","command":"…","exit":101,"errors":3,"omitted":0,"output_lines":2160}

See docs/CI_ERRORS.md for the fields. The lines go to the log, not to a file or an artifact, because
GitHub masks secrets only in logs. The complete output stays above them, unchanged.
"""
import fcntl
import json
import os
import re
import select
import signal
import struct
import subprocess
import sys
import termios

PREFIX = "ci-error: "
MAX_ERRORS = 20
MAX_MESSAGE = 4000
# All messages of a step together; many errors share it evenly.
MAX_TEXT = 24000
TAIL_LINES = 30

ANSI = re.compile(r"\x1b\[[0-9;]*[A-Za-z]")
RESULT = re.compile(r"^test (\S+)(?: - should panic)? \.\.\. (ok|FAILED|ignored)\b")
SUMMARY_FAILED = re.compile(r"^test result: FAILED\. \d+ passed; (\d+) failed")
PANIC = re.compile(r"^thread '(.*?)' (?:\(\d+\) )?panicked at (?:(.+?):(\d+):\d+:$)?(.*)$")
CAPTURED = re.compile(r"^---- (\S+) stdout ----$")
LONG_RUNNING = re.compile(r"^test (\S+) has been running for over \d+ seconds$")
TIMED_OUT = re.compile(r"\bTIMEOUT after \d+s|\btimed out after \d+ ?s", re.I)
RUSTC = re.compile(r"^error(?:\[(E\d+)\])?: (.+)$")
RUSTC_AT = re.compile(r"^\s*--> (.+?):(\d+):\d+$")
# Cargo and just only repeat that something above them failed.
RUSTC_ECHO = re.compile(r"^(could not compile|aborting due to|recipe `|test failed, to rerun|\d+ targets? failed|process didn't exit)")
KOTLIN = re.compile(r"^e: (?:file://)?(\S+?\.kts?):(\d+):\d+:? (.+)$")
GRADLE = "* What went wrong:"
# Where a panic message stops when it is printed between other output.
PANIC_END = re.compile(
    r"^(note: run with `RUST_BACKTRACE|note: Some details are omitted|stack backtrace:|thread '.*' (\(\d+\) )?panicked at "
    r"|test \S+ (\.\.\. |has been running)|---- \S+ stdout ----$|failures:$|successes:$|test result: |running \d+ tests?$)")


def clip(text, limit=MAX_MESSAGE):
    """The text, or its start and end when it is too long, saying how much is missing."""
    if len(text) <= limit:
        return text
    head = limit // 4
    tail = limit - head
    return f"{text[:head]}\n[… {len(text) - head - tail} characters left out …]\n{text[-tail:]}"


def block(lines, start, end):
    while start < end and not lines[start].strip():
        start += 1
    while end > start and not lines[end - 1].strip():
        end -= 1
    return "\n".join(lines[start:end])


def test_errors(lines):
    """One error per failed libtest test, with the whole message of the panic that failed it."""
    failed, finished, running, panics, captured = {}, set(), {}, {}, {}
    for i, line in enumerate(lines):
        if m := RESULT.match(line):
            finished.add(m[1])
            if m[2] == "FAILED":
                failed.setdefault(m[1], i)
        elif m := LONG_RUNNING.match(line):
            running.setdefault(m[1], i)
        elif m := CAPTURED.match(line):
            failed.setdefault(m[1], i)
            captured[m[1]] = i
        elif m := PANIC.match(line):
            end = i + 1
            while end < len(lines) and not PANIC_END.match(lines[end]):
                end += 1
            message = block(lines, i + 1, end) if m[2] else m[4]
            panics.setdefault(m[1], []).append((i, m[2], int(m[3]) if m[3] else None, message))
        elif line == "failures:":
            # The closing list of names; the output blocks before it start with `----`.
            j = i + 1
            while j < len(lines) and re.match(r"^    \S+$", lines[j]):
                failed.setdefault(lines[j].strip(), j)
                j += 1
    errors = []
    for name, at in failed.items():
        error = {"kind": "test", "name": name}
        found = panics.get(name)
        if not found and name in captured:
            # Run on one thread, libtest's tests panic on `main`; the block still names the test.
            start = captured[name]
            end = next((j for j in range(start + 1, len(lines)) if CAPTURED.match(lines[j]) or lines[j] == "failures:"), len(lines))
            found = [p for p in panics.get("main", []) if start < p[0] < end]
            if not found:
                error["message"], at = block(lines, start + 1, end), start
        if not found and "message" not in error and len(failed) == 1:
            found = panics.get("main")
        if found:
            at, file, line, message = found[-1]
            if file:
                error.update(file=file, line=line)
            error["message"] = message
        error.setdefault("message", "")
        error["output_line"] = at + 1
        errors.append(error)
    return errors, {name: at for name, at in running.items() if name not in finished}


def errors_in(lines, status):
    errors, unfinished = test_errors(lines)
    timeout = next((i for i, line in enumerate(lines) if TIMED_OUT.search(line)), None)
    if timeout is not None or status == 124:
        at = timeout if timeout is not None else len(lines) - 1
        message = lines[at] if lines else ""
        if unfinished:
            message += "\nstill running: " + ", ".join(unfinished)
        errors.insert(0, {"kind": "timeout", "message": message, "output_line": at + 1})
    in_test = {e["output_line"] for e in errors}
    seen = set()
    for i, line in enumerate(lines):
        if i + 1 in in_test:
            continue
        if (m := RUSTC.match(line)) and not RUSTC_ECHO.match(m[2]):
            end = i + 1
            while end < len(lines) and lines[end].strip():
                end += 1
            at = next((a for l in lines[i + 1:end] if (a := RUSTC_AT.match(l))), None)
            if not at:
                continue  # a program's own `error: …`, which the closing lines show in context
            error = {"kind": "compile", "name": m[1] or "error", "file": at[1], "line": int(at[2]), "message": block(lines, i, end)}
        elif m := KOTLIN.match(line):
            error = {"kind": "compile", "name": "kotlin", "file": m[1], "line": int(m[2]), "message": m[3]}
        elif line == GRADLE and not errors:
            end = next((j for j in range(i + 1, len(lines)) if lines[j].startswith("* Try:")), min(len(lines), i + 30))
            error = {"kind": "build", "name": "gradle", "message": block(lines, i + 1, end)}
        else:
            continue
        if error["message"] in seen:
            continue
        seen.add(error["message"])
        errors.append({**error, "output_line": i + 1})
    if not errors:
        # No known shape: the closing lines, marked as such, so that a reader knows it is a guess.
        kept = [i for i, line in enumerate(lines) if line.strip()][-TAIL_LINES:]
        if kept:
            errors.append({"kind": "unknown", "message": "\n".join(lines[i] for i in kept), "output_line": kept[0] + 1})
    return errors


def report(output, status, command):
    # Split on newlines only: a program's form feeds and separators must not shift the line numbers.
    lines = [ANSI.sub("", line).rstrip("\r") for line in output.rstrip("\n").split("\n")] if output else []
    errors = errors_in(lines, status)
    shown = errors[:MAX_ERRORS]
    limit = min(MAX_MESSAGE, MAX_TEXT // max(1, len(shown)))
    out = [{"v": 1, **e, "message": clip(e["message"], limit)} for e in shown]
    out.append({"v": 1, "kind": "step", "command": command, "exit": status, "errors": len(errors),
                "omitted": len(errors) - len(shown), "output_lines": len(lines)})
    return "".join(PREFIX + json.dumps(e, ensure_ascii=False) + "\n" for e in out)


def command_of(script):
    """The script's last command, which names the step better than its setup lines do."""
    with open(script, encoding="utf-8", errors="replace") as f:
        lines = [line.strip() for line in f if line.strip() and not line.strip().startswith("#")]
    return next((line for line in reversed(lines) if not re.match(r"^(fi|done|esac|[)}]+)(\W|$)", line)), "")[:200]


def run(script):
    """Run the script, printing its output as it comes and keeping it for the report.

    The step ends when its shell does. A background process it leaves behind still holds the
    output open, so waiting for the end of the output would never return.
    """
    out = sys.stdout.buffer
    child = subprocess.Popen(["bash", "-e", script], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    for sig in (signal.SIGINT, signal.SIGTERM):
        signal.signal(sig, lambda number, _: child.send_signal(number))
    pipe = child.stdout.fileno()
    chunks = []

    def copy(limit):
        chunk = os.read(pipe, limit)
        chunks.append(chunk)
        out.write(chunk)
        out.flush()
        return len(chunk)

    is_open = True
    while child.poll() is None:
        if not is_open:
            child.wait()
        elif select.select([pipe], [], [], 0.1)[0]:
            is_open = copy(1 << 16) > 0
    # All that the shell wrote is in the pipe now; a process it left behind may never stop adding.
    left = struct.unpack("i", fcntl.ioctl(pipe, termios.FIONREAD, b"\0" * 4))[0]
    while left > 0:
        left -= copy(left)
    status = child.wait()
    if status > 0:
        text = b"".join(chunks)
        if text and not text.endswith(b"\n"):
            out.write(b"\n")
        try:
            lines = report(text.decode("utf-8", "replace"), status, command_of(script))
            out.write(lines.encode("utf-8", "replace"))
        except Exception as error:  # the step's own status must survive a report that can't be made
            out.write(f"ci-step: no error report: {error!r}\n".encode())
        out.flush()
    return status if status >= 0 else 128 - status


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: ci-step.py <step script>")
    sys.exit(run(sys.argv[1]))

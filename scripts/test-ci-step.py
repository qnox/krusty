#!/usr/bin/env python3
"""ci-step.py: a failed step ends its log with its errors; its output and status stay as they were."""
import importlib.util
import json
import os
import re
import signal
import subprocess
import sys
import tempfile
import time
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SCRIPT = os.path.join(ROOT, "scripts", "ci-step.py")
spec = importlib.util.spec_from_file_location("ci_step", SCRIPT)
ci_step = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ci_step)


def errors(output, status=101):
    """The report's errors without the closing step line and the version."""
    lines = ci_step.report(output, status, "cmd").splitlines()
    parsed = [json.loads(line.removeprefix(ci_step.PREFIX)) for line in lines]
    assert parsed[-1]["kind"] == "step"
    return [{k: v for k, v in e.items() if k != "v"} for e in parsed[:-1]]


class Report(unittest.TestCase):
    maxDiff = None

    def test_a_captured_panic_is_one_error_with_its_whole_message(self):
        self.assertEqual(errors(
            "running 2 tests\ntest a::good ... ok\ntest a::bad ... FAILED\n\nfailures:\n\n"
            "---- a::bad stdout ----\n\nthread 'a::bad' (12) panicked at tests/a.rs:7:5:\n"
            "assertion `left == right` failed: count\n  left: 3\n right: 2\n"
            "note: run with `RUST_BACKTRACE=1` environment variable to display a backtrace\n\n\n"
            "failures:\n    a::bad\n\ntest result: FAILED. 1 passed; 1 failed; 0 ignored\n"),
            [{"kind": "test", "name": "a::bad", "file": "tests/a.rs", "line": 7,
              "message": "assertion `left == right` failed: count\n  left: 3\n right: 2", "output_line": 9}])

    def test_an_uncaptured_panic_keeps_blank_lines_and_ends_at_the_result(self):
        self.assertEqual(errors(
            "thread 'lane' (3) panicked at tests/l.rs:1:2:\n2 cases:\n\n  a.kt: x\n  b.kt: y\n"
            "test lane ... FAILED\n\nfailures:\n\nfailures:\n    lane\n\ntest result: FAILED. 0 passed; 1 failed\n"),
            [{"kind": "test", "name": "lane", "file": "tests/l.rs", "line": 1,
              "message": "2 cases:\n\n  a.kt: x\n  b.kt: y", "output_line": 1}])

    def test_a_panic_of_a_passing_test_is_not_an_error(self):
        self.assertEqual([e["name"] for e in errors(
            "thread 'ok_one' panicked at a.rs:1:1:\nexpected\ntest ok_one ... ok\n"
            "thread 'bad_one' panicked at a.rs:2:1:\nreal\ntest bad_one ... FAILED\n")], ["bad_one"])

    def test_single_threaded_tests_panic_on_main(self):
        self.assertEqual([(e["name"], e["message"]) for e in errors(
            "test a ... FAILED\ntest b ... FAILED\n\nfailures:\n\n---- a stdout ----\nthread 'main' panicked at x.rs:1:1:\none\n\n"
            "---- b stdout ----\nthread 'main' panicked at x.rs:2:1:\ntwo\n\nfailures:\n    a\n    b\n")], [("a", "one"), ("b", "two")])

    def test_a_returned_error_is_the_message(self):
        self.assertEqual(errors("test a ... FAILED\n\nfailures:\n\n---- a stdout ----\nError: \"no jar\"\n\n\nfailures:\n    a\n"),
                         [{"kind": "test", "name": "a", "message": "Error: \"no jar\"", "output_line": 5}])

    def test_a_timeout_names_the_tests_still_running(self):
        self.assertEqual(errors(
            "test slow has been running for over 60 seconds\ntest hung has been running for over 60 seconds\n"
            "test slow ... ok\ne2e: TIMEOUT after 3600s\n", 124),
            [{"kind": "timeout", "message": "e2e: TIMEOUT after 3600s\nstill running: hung", "output_line": 4}])

    def test_compiler_errors_carry_their_place(self):
        self.assertEqual(errors(
            "\x1b[1m\x1b[91merror[E0308]\x1b[0m: mismatched types\n  --> src/a.rs:3:9\n   |\n3  | x\n\n"
            "error: aborting due to 1 previous error\n\nerror: could not compile `krusty`\n"
            "e: file:///w/A.kt:4:2 Unresolved reference 'x'.\n"),
            [{"kind": "compile", "name": "E0308", "file": "src/a.rs", "line": 3,
              "message": "error[E0308]: mismatched types\n  --> src/a.rs:3:9\n   |\n3  | x", "output_line": 1},
             {"kind": "compile", "name": "kotlin", "file": "/w/A.kt", "line": 4, "message": "Unresolved reference 'x'.", "output_line": 9}])

    def test_a_gradle_failure_says_what_went_wrong(self):
        self.assertEqual(errors("FAILURE: Build failed with an exception.\n\n* What went wrong:\nNo such task 'x'.\n\n* Try:\n> scan\n", 1),
                         [{"kind": "build", "name": "gradle", "message": "No such task 'x'.", "output_line": 3}])

    def test_an_unknown_failure_is_marked_and_keeps_the_end(self):
        got = errors("".join(f"line {i}\n" for i in range(100)), 1)
        self.assertEqual([(e["kind"], e["output_line"]) for e in got], [("unknown", 71)])
        self.assertEqual(got[0]["message"].splitlines()[-1], "line 99")

    def test_long_messages_and_long_lists_say_what_is_left_out(self):
        out = "".join(f"test t{i} ... FAILED\n" for i in range(25))
        lines = ci_step.report(out, 101, "c").splitlines()
        self.assertEqual(len(lines), 21)
        self.assertEqual({k: v for k, v in json.loads(lines[-1].removeprefix(ci_step.PREFIX)).items() if k in ("errors", "omitted")},
                         {"errors": 25, "omitted": 5})
        text = ci_step.clip("a" * 3000 + "b" * 3000)
        self.assertIn("[… 2000 characters left out …]", text)
        self.assertTrue(text.startswith("aaa") and text.endswith("bbb"))

    def test_many_long_messages_share_one_limit(self):
        out = "".join(f"thread 't{i}' panicked at x.rs:1:1:\n{'m' * 5000}\ntest t{i} ... FAILED\n" for i in range(20))
        self.assertLess(len(ci_step.report(out, 101, "c")), 30000)

    def test_line_numbers_count_newlines_only(self):
        self.assertEqual(errors("a\x0cb\u2028c\nthread 't' panicked at x.rs:1:1:\nm\ntest t ... FAILED\n")[0]["output_line"], 2)


class Run(unittest.TestCase):
    def step(self, script, **options):
        with tempfile.TemporaryDirectory() as directory:
            path = os.path.join(directory, "step.sh")
            with open(path, "w", encoding="utf-8") as f:
                f.write(script)
            return subprocess.run([sys.executable, SCRIPT, path], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, **options)

    def test_a_passing_step_prints_only_its_own_output(self):
        got = self.step("echo out\necho err >&2\nprintf end\n")
        self.assertEqual((got.returncode, got.stdout), (0, "out\nerr\nend"))

    def test_a_failing_step_keeps_its_status_and_stops_at_the_failure(self):
        got = self.step("printf before\n(exit 124)\necho after\n")
        self.assertEqual(got.returncode, 124)
        self.assertEqual(got.stdout.splitlines()[0], "before")
        self.assertNotIn("\nafter\n", got.stdout)
        self.assertEqual(json.loads(got.stdout.splitlines()[-1].removeprefix(ci_step.PREFIX)),
                         {"v": 1, "kind": "step", "command": "echo after", "exit": 124, "errors": 1, "omitted": 0, "output_lines": 1})

    def test_a_background_process_does_not_hold_the_step(self):
        started = time.monotonic()
        self.assertEqual(self.step("sleep 20 &\necho started\n", timeout=15).stdout, "started\n")
        self.assertLess(time.monotonic() - started, 10)

    def test_a_background_process_that_never_stops_writing_does_not_hold_the_step(self):
        got = self.step("(while :; do echo progress; done) &\nsleep 0.3\necho last\nexit 3\n", timeout=15)
        self.assertEqual(got.returncode, 3)
        self.assertIn("last\n", got.stdout)

    def test_output_written_through_dev_stderr_or_after_a_closed_stdout_is_kept(self):
        self.assertEqual(self.step("echo one\necho two > /dev/stderr\necho three\n").stdout, "one\ntwo\nthree\n")
        got = self.step("echo one\nexec >&- 2>&-\nsleep 0.3\nexit 7\n")
        self.assertEqual((got.returncode, got.stdout.splitlines()[0]), (7, "one"))

    def test_large_output_arrives_whole(self):
        self.assertEqual(self.step("seq 300000\n").stdout.count("\n"), 300000)

    def test_a_cancelled_step_passes_the_signal_on(self):
        with tempfile.TemporaryDirectory() as directory:
            path = os.path.join(directory, "step.sh")
            with open(path, "w", encoding="utf-8") as f:
                f.write("trap 'echo stopped; exit 143' TERM\necho ready\nwhile :; do sleep 0.1; done\n")
            step = subprocess.Popen([sys.executable, SCRIPT, path], stdout=subprocess.PIPE, text=True)
            self.assertEqual(step.stdout.readline(), "ready\n")
            step.send_signal(signal.SIGTERM)
            rest, _ = step.communicate(timeout=10)
        self.assertEqual((step.returncode, rest.splitlines()[0]), (143, "stopped"))

    def test_the_workflow_runs_no_wrapped_step_before_its_checkout(self):
        with open(os.path.join(ROOT, ".github/workflows/ci.yml"), encoding="utf-8") as f:
            text = f.read()
        jobs = re.findall(r"^  ([\w-]+):\n((?:(?!^  \S).*\n)*)", text.split("\njobs:\n")[1], re.M)
        wrapped = [(name, body) for name, body in jobs if "shell: python3 scripts/ci-step.py {0}" in body]
        self.assertEqual([name for name, _ in wrapped],
                         ["lint", "plugin-host", "ci", "build-tool-bins", "e2e", "conformance", "gradle", "tool-checks"])
        anchors = {m[1]: m[2] for m in re.finditer(r"^      - &([\w-]+)\n((?:(?!^      - ).*\n)*)", text, re.M)}
        for name, body in wrapped:
            before = body.split("    steps:\n")[1].split("uses: actions/checkout@")[0]
            for anchor in re.findall(r"^      - \*([\w-]+)$", before, re.M):
                before += anchors[anchor]
            self.assertEqual(len(re.findall(r"^\s+run:", before, re.M)), len(re.findall(r"^\s+shell: bash$", before, re.M)), name)


if __name__ == "__main__":
    unittest.main()

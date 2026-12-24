#!/usr/bin/env python3
"""The corpus setup and output inventory: `outputs.py` snapshots each listed compile output wherever
the task writes it and clears it before the next build, `pin.py` rewrites exactly one Kotlin version
assignment, and `run.sh` stops before any build when a setup step fails."""
import json
import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)

import outputs  # noqa: E402
import pin  # noqa: E402


def write(path, data):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, 'w') as f:
        f.write(data)


def read(path):
    with open(path) as f:
        return f.read()


class Outputs(unittest.TestCase):
    def test_a_nonstandard_destination_is_snapshotted_and_cleared_between_modes(self):
        with tempfile.TemporaryDirectory() as work:
            root = f'{work}/src/p'
            write(f'{root}/app/gen/classes/a/A.class', 'A')
            write(f'{root}/app/build/classes/kotlin/main/a/B.class', 'B')
            write(f'{root}/app/src/main/kotlin/A.kt', 'class A\nclass B\n')
            manifest = f'{work}/logs/p.kotlinc.compilations.tsv'
            write(manifest, ':app:compileCustomKotlin\tapp/gen/classes\n'
                            ':app:compileKotlin\tapp/build/classes/kotlin/main\n')
            outputs.snapshot(manifest, root, f'{work}/out/p/kotlinc')
            self.assertEqual(read(f'{work}/out/p/kotlinc/app/gen/classes/a/A.class'), 'A')
            self.assertEqual(read(f'{work}/out/p/kotlinc/app/build/classes/kotlin/main/a/B.class'), 'B')
            self.assertFalse(os.path.exists(f'{root}/app/gen/classes'))
            self.assertFalse(os.path.exists(f'{root}/app/build/classes/kotlin/main'))
            self.assertTrue(os.path.exists(f'{root}/app/src/main/kotlin/A.kt'))

            # The second build compiles only the standard destination: the kotlinc classes of the
            # custom one are gone, so they cannot be read as krusty's.
            write(f'{root}/app/build/classes/kotlin/main/a/B.class', 'B')
            krusty = f'{work}/logs/p.krusty.compilations.tsv'
            write(krusty, read(manifest))
            outputs.snapshot(krusty, root, f'{work}/out/p/krusty')
            self.assertFalse(os.path.exists(f'{work}/out/p/krusty/app/gen/classes'))
            subprocess.run([sys.executable, os.path.join(HERE, 'compare.py'), work, 'p', '0'],
                           check=True, stdout=subprocess.DEVNULL)
            with open(f'{work}/out/p/compare.json') as f:
                rows = {r['task']: r for r in json.load(f)['rows']}
            self.assertEqual((rows[':app:compileCustomKotlin']['built'],
                              rows[':app:compileCustomKotlin']['identical']), (False, 0))
            self.assertEqual((rows[':app:compileKotlin']['built'],
                              rows[':app:compileKotlin']['identical']), (True, 1))

    def test_an_output_that_is_not_task_owned_is_rejected_before_anything_moves(self):
        cases = {
            'outside the root': ':a:compileKotlin\t../elsewhere\n',
            'absolute': ':a:compileKotlin\t/tmp/classes\n',
            'the root itself': ':a:compileKotlin\t.\n',
            'shared': ':a:compileKotlin\tout\n:b:compileKotlin\tout\n',
            'nested': ':a:compileKotlin\tout\n:b:compileKotlin\tout/b\n',
            'malformed': ':a:compileKotlin\n',
        }
        for case, manifest_text in cases.items():
            with self.subTest(case), tempfile.TemporaryDirectory() as work:
                write(f'{work}/root/out/A.class', 'A')
                write(f'{work}/root/out/b/B.class', 'B')
                write(f'{work}/m.tsv', manifest_text)
                with self.assertRaises(outputs.InventoryError):
                    outputs.snapshot(f'{work}/m.tsv', f'{work}/root', f'{work}/snapshot')
                self.assertEqual(read(f'{work}/root/out/A.class'), 'A')
                self.assertFalse(os.path.exists(f'{work}/snapshot'))


class Pin(unittest.TestCase):
    def test_exactly_one_assignment_is_rewritten(self):
        with tempfile.TemporaryDirectory() as work:
            write(f'{work}/libs.versions.toml', '[versions]\nkotlin = "2.1.0"\nkotlinx = "1.0"\n')
            pin.rewrite(f'{work}/libs.versions.toml', 'kotlin', '2.4.21')
            self.assertEqual(read(f'{work}/libs.versions.toml'),
                             '[versions]\nkotlin = "2.4.21"\nkotlinx = "1.0"\n')
            write(f'{work}/gradle.properties', 'kotlin_version=2.1.0\nother=1\n')
            pin.rewrite(f'{work}/gradle.properties', 'kotlin_version', '2.4.21')
            self.assertEqual(read(f'{work}/gradle.properties'), 'kotlin_version=2.4.21\nother=1\n')
            write(f'{work}/Versions.kt', 'object Versions {\n    const val kotlin = "1.8.10"\n    const val kotlinStdlib = kotlin\n}\n')
            pin.rewrite(f'{work}/Versions.kt', 'kotlin', '2.4.21')
            self.assertEqual(read(f'{work}/Versions.kt'),
                             'object Versions {\n    const val kotlin = "2.4.21"\n    const val kotlinStdlib = kotlin\n}\n')

    def test_an_unmatched_or_repeated_key_fails_and_leaves_the_file(self):
        for text in ('[versions]\nkotlinVersion = "2.1.0"\n', 'kotlin = "1"\nkotlin = "2"\n'):
            with self.subTest(text), tempfile.TemporaryDirectory() as work:
                write(f'{work}/libs.versions.toml', text)
                with self.assertRaises(ValueError):
                    pin.rewrite(f'{work}/libs.versions.toml', 'kotlin', '2.4.21')
                self.assertEqual(read(f'{work}/libs.versions.toml'), text)


class Setup(unittest.TestCase):
    """`run.sh` against a local repository: a failed setup step ends the run before any build."""

    def run_corpus(self, work, commit, pin_spec):
        projects = f'{work}/projects.tsv'
        write(projects, f'p\tfile://{work}/upstream\t{commit}\t.\t21\t{pin_spec}\n')
        env = dict(os.environ, CORPUS_PROJECTS=projects)
        return subprocess.run(['bash', os.path.join(HERE, 'run.sh'), 'p', f'{work}/corpus',
                               '/nonexistent/krusty', '/nonexistent/repository', '0'],
                              env=env, capture_output=True, text=True)

    def upstream(self, work):
        repo = f'{work}/upstream'
        write(f'{repo}/gradle.properties', 'kotlin.code.style=official\n')
        write(f'{repo}/gradlew', '#!/bin/sh\necho gradle ran >&2\nexit 0\n')
        git = ['git', '-C', repo, '-c', 'user.name=t', '-c', 'user.email=t@t']
        subprocess.run(['git', 'init', '-q', repo], check=True)
        subprocess.run(git + ['add', '.'], check=True)
        subprocess.run(git + ['commit', '-qm', 'init'], check=True)
        return subprocess.run(git + ['rev-parse', 'HEAD'], check=True, capture_output=True,
                              text=True).stdout.strip()

    def assert_stopped_before_building(self, work, result, message):
        self.assertNotEqual(result.returncode, 0, result.stderr)
        self.assertIn(message, result.stderr)
        self.assertFalse(os.path.exists(f'{work}/corpus/logs/STATUS'))

    def test_a_failed_fetch_stops_before_any_build(self):
        with tempfile.TemporaryDirectory() as work:
            self.upstream(work)
            result = self.run_corpus(work, '0' * 40, '-')
            self.assert_stopped_before_building(work, result, '')

    def test_an_unmatched_version_pin_stops_before_any_build(self):
        with tempfile.TemporaryDirectory() as work:
            commit = self.upstream(work)
            result = self.run_corpus(work, commit, 'gradle.properties:kotlin_version=2.4.21')
            self.assert_stopped_before_building(
                work, result, "expected exactly one assignment of 'kotlin_version', found 0")
            self.assertEqual(read(f'{work}/corpus/src/p/gradle.properties'),
                             'kotlin.code.style=official\n')

    def test_a_pin_rewrites_to_its_declared_version_not_newest(self):
        with tempfile.TemporaryDirectory() as work:
            repo = f'{work}/upstream'
            write(f'{repo}/gradle.properties', 'kotlin_version=2.1.0\n')
            git = ['git', '-C', repo, '-c', 'user.name=t', '-c', 'user.email=t@t']
            subprocess.run(['git', 'init', '-q', repo], check=True)
            subprocess.run(git + ['add', '.'], check=True)
            subprocess.run(git + ['commit', '-qm', 'init'], check=True)
            commit = subprocess.run(git + ['rev-parse', 'HEAD'], check=True, capture_output=True,
                                    text=True).stdout.strip()
            projects = f'{work}/projects.tsv'
            write(projects, f'p\tfile://{repo}\t{commit}\t.\t21\tgradle.properties:kotlin_version=2.4.21\n')
            env = dict(os.environ, CORPUS_PROJECTS=projects)
            result = subprocess.run(
                ['bash', os.path.join(HERE, 'checkout.sh'), 'p', f'{work}/checkout'],
                env=env, capture_output=True, text=True)
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertEqual(read(f'{work}/checkout/gradle.properties'), 'kotlin_version=2.4.21\n')

    def test_a_pin_without_a_version_stops_before_any_build(self):
        with tempfile.TemporaryDirectory() as work:
            commit = self.upstream(work)
            result = self.run_corpus(work, commit, 'gradle.properties:kotlin_version')
            self.assert_stopped_before_building(work, result, 'invalid Kotlin version pin')

    def test_a_pin_with_an_unlisted_kotlin_version_stops_before_any_build(self):
        with tempfile.TemporaryDirectory() as work:
            commit = self.upstream(work)
            result = self.run_corpus(work, commit, 'gradle.properties:kotlin_version=9.9.9')
            self.assert_stopped_before_building(work, result, 'is not listed in kotlin-versions')


class Sampling(unittest.TestCase):
    """`run.sh` run again in the same work directory leaves only that run's samples and graph."""

    def run_corpus(self, work, commit, perf=None):
        projects = f'{work}/projects.tsv'
        write(projects, f'p\tfile://{work}/upstream\t{commit}\t.\t21\t-\n')
        env = dict(os.environ, CORPUS_PROJECTS=projects)
        env.pop('CORPUS_PERF', None)
        env.pop('CORPUS_FLAMEGRAPH', None)
        if perf:
            env.update(CORPUS_PERF=perf, CORPUS_FLAMEGRAPH=f'{work}/flamegraph')
        result = subprocess.run(['bash', os.path.join(HERE, 'run.sh'), 'p', f'{work}/corpus',
                                 '/nonexistent/krusty', '/nonexistent/repository', '0'],
                                env=env, capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)
        with open(f'{work}/corpus/out/p/compare.json') as f:
            return json.load(f)

    def upstream(self, work):
        """A build that compiles nothing, a perf that records one krusty sample or none, and a
        flame graph drawer."""
        repo = f'{work}/upstream'
        write(f'{repo}/gradlew', '#!/bin/sh\n: > "$CORPUS_COMPILATIONS"\n')
        os.chmod(f'{repo}/gradlew', 0o755)
        for perf, sample in (('perf', 'krusty 1 cycles:\n\t1 main+0x1 (/bin/krusty)\n\n'),
                             ('silent-perf', '')):
            # A background job starts with SIGINT ignored; `perf record` installs its own handler.
            write(f'{work}/{perf}', '#!/usr/bin/env python3\n'
                                    'import signal, sys\n'
                                    "if sys.argv[1] == 'record':\n"
                                    '    signal.signal(signal.SIGINT, lambda *_: sys.exit(0))\n'
                                    '    signal.pause()\n'
                                    f'sys.stdout.write({sample!r})\n')
            os.chmod(f'{work}/{perf}', 0o755)
        write(f'{work}/flamegraph', '#!/bin/sh\necho "<svg>$2</svg>"\n')
        os.chmod(f'{work}/flamegraph', 0o755)
        git = ['git', '-C', repo, '-c', 'user.name=t', '-c', 'user.email=t@t']
        subprocess.run(['git', 'init', '-q', repo], check=True)
        subprocess.run(git + ['add', '.'], check=True)
        subprocess.run(git + ['commit', '-qm', 'init'], check=True)
        return subprocess.run(git + ['rev-parse', 'HEAD'], check=True, capture_output=True,
                              text=True).stdout.strip()

    def test_an_unsampled_run_keeps_no_earlier_samples_or_graph(self):
        with tempfile.TemporaryDirectory() as work:
            commit = self.upstream(work)
            sampled = self.run_corpus(work, commit, f'{work}/perf')
            self.assertEqual(sampled['hotspots'],
                             dict(samples=1, functions=[dict(function='main', self=1, total=1)]))
            self.assertEqual(read(f'{work}/corpus/logs/p.krusty.svg'), '<svg>p: krusty</svg>\n')

            unsampled = self.run_corpus(work, commit)
            self.assertIsNone(unsampled['hotspots'])
            self.assertFalse(os.path.exists(f'{work}/corpus/logs/p.krusty.folded'))
            self.assertFalse(os.path.exists(f'{work}/corpus/logs/p.krusty.svg'))

    def test_a_run_sampling_nothing_keeps_no_earlier_graph(self):
        with tempfile.TemporaryDirectory() as work:
            commit = self.upstream(work)
            self.run_corpus(work, commit, f'{work}/perf')
            self.assertTrue(os.path.exists(f'{work}/corpus/logs/p.krusty.svg'))

            empty = self.run_corpus(work, commit, f'{work}/silent-perf')
            self.assertEqual(empty['hotspots'], dict(samples=0, functions=[]))
            self.assertEqual(read(f'{work}/corpus/logs/p.krusty.folded'), '')
            self.assertFalse(os.path.exists(f'{work}/corpus/logs/p.krusty.svg'))


if __name__ == '__main__':
    unittest.main()


class Repro(unittest.TestCase):
    """`repro.sh` compiles one compilation the way the verify build does and prints its errors."""

    def test_one_compilation_is_verified_and_its_errors_printed(self):
        self.run_repro(dict(KRUSTY_BINARY='/k/krusty'), '/k/krusty')

    def test_the_default_build_uses_the_executable_cargo_reports(self):
        # Cargo's target directory is configurable; the binary is wherever Cargo says it wrote it.
        with tempfile.TemporaryDirectory() as tools:
            built = f'{tools}/elsewhere/gate/krusty'
            write(built, '#!/bin/sh\n')
            os.chmod(built, 0o755)
            write(f'{tools}/cargo', '#!/bin/sh\n'
                                    'echo \'{"reason":"compiler-artifact","target":{"name":"krusty-cli"},"executable":null}\'\n'
                                    f'echo \'{{"reason":"compiler-artifact","target":{{"name":"krusty"}},"executable":"{built}"}}\'\n'
                                    'echo \'{"reason":"build-finished","success":true}\'\n')
            os.chmod(f'{tools}/cargo', 0o755)
            self.run_repro(dict(PATH=f"{tools}:{os.environ['PATH']}"), built)

    def run_repro(self, extra_env, binary):
        with tempfile.TemporaryDirectory() as work:
            repo = f'{work}/upstream'
            # Records the arguments, and writes the record krusty's verify compile would.
            write(f'{repo}/gradlew', '#!/bin/sh\n'
                                     'echo "$@" > "$ARGS_SEEN"\n'
                                     'record="$PWD/a/build/krusty/verify/compileKotlin.json"\n'
                                     'mkdir -p "$(dirname "$record")"\n'
                                     'printf ":a:compileKotlin\\t%s\\n" "$record" > "$CORPUS_VERIFY_RECORDS"\n'
                                     'printf \'{"outcome": {"status": "failed", "errors": '
                                     '["file://%s/a/A.kt:1:1: error: boom"]}}\' "$PWD" > "$record"\n')
            os.chmod(f'{repo}/gradlew', 0o755)
            git = ['git', '-C', repo, '-c', 'user.name=t', '-c', 'user.email=t@t']
            subprocess.run(['git', 'init', '-q', repo], check=True)
            subprocess.run(git + ['add', '.'], check=True)
            subprocess.run(git + ['commit', '-qm', 'init'], check=True)
            commit = subprocess.run(git + ['rev-parse', 'HEAD'], check=True, capture_output=True,
                                    text=True).stdout.strip()
            write(f'{work}/projects.tsv', f'p\tfile://{repo}\t{commit}\t.\t21\t-\n')
            env = dict(os.environ, CORPUS_PROJECTS=f'{work}/projects.tsv', ARGS_SEEN=f'{work}/args',
                       KRUSTY_PLUGIN_REPOSITORY='/k/repository', KRUSTY_PLUGIN_VERSION='0')
            env.pop('KRUSTY_BINARY', None)
            env.update(extra_env)
            result = subprocess.run(['bash', os.path.join(HERE, 'repro.sh'), 'p', ':a:compileKotlin',
                                     f'{work}/repro'], env=env, capture_output=True, text=True)
            args = read(f'{work}/args')
        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertEqual(result.stdout, ':a:compileKotlin: failed\n  a/A.kt:1:1: error: boom\n')
        self.assertIn(f'-Pkrusty.binary={binary} krustyVerify -x krustyVerify :a:compileKotlinKrustyVerify', args)

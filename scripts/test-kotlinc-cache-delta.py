#!/usr/bin/env python3
"""Tests for scripts/kotlinc-cache-delta.py and its CI workflow wiring."""

from __future__ import annotations

import importlib.util
import json
import os
import subprocess
import sys
import tarfile
import tempfile
import time
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SCRIPT = ROOT / "scripts/kotlinc-cache-delta.py"
DAY = 86_400

spec = importlib.util.spec_from_file_location("kotlinc_cache_delta", SCRIPT)
assert spec and spec.loader
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)


def delta_tar_names(delta_dir: Path) -> set[str]:
    archive = delta_dir / mod.DELTA_ARCHIVE_NAME
    with tarfile.open(archive, "r") as tf:
        return set(tf.getnames())


def delta_tar_read_bytes(delta_dir: Path, member: str) -> bytes:
    archive = delta_dir / mod.DELTA_ARCHIVE_NAME
    with tarfile.open(archive, "r") as tf:
        f = tf.extractfile(member)
        assert f is not None
        return f.read()


def run_cli(*args: str) -> subprocess.CompletedProcess[str]:
    return subprocess.run(
        [sys.executable, str(SCRIPT), *args],
        cwd=ROOT,
        text=True,
        capture_output=True,
        check=True,
    )


def parse_github_output(path: Path) -> dict[str, str]:
    out: dict[str, str] = {}
    for line in path.read_text(encoding="utf-8").splitlines():
        if "=" in line:
            k, v = line.split("=", 1)
            out[k] = v
    return out


class KotlincCacheDeltaTests(unittest.TestCase):
    def test_byte_dump_add_refresh_and_expire_unused(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            ci_dir = tmp / "ci_dumps"
            master_dir = tmp / "master_dumps"
            ci_dir.mkdir()
            master_dir.mkdir()

            t0 = 1_700_000_000
            fp1 = int("0" * 31 + "1", 16)
            fp2 = int("0" * 31 + "2", 16)
            fp3 = int("0" * 31 + "3", 16)
            blob1, blob2, blob3 = "a" * 32, "b" * 32, "c" * 32

            initial_modules = {
                "box_a": {
                    "active": [("2.5.0", fp1, blob1)],
                    "stale": [("2.5.0", fp2, blob2)],
                }
            }
            initial_blobs = {blob1: b"active-blob", blob2: b"stale-blob"}
            (ci_dir / mod.ARCHIVE_NAME).write_bytes(mod.serialize_byte_dump(initial_modules, initial_blobs))
            sk1 = mod.slot_key("box_a", "active", "2.5.0", f"{fp1:032x}")
            sk2 = mod.slot_key("box_a", "stale", "2.5.0", f"{fp2:032x}")
            # sk1 is 3d old (eligible for >=2d refresh); sk2 is 8d old (>7d unused -> expire).
            mod.write_last_used(ci_dir, {sk1: t0 - 3 * DAY, sk2: t0 - 8 * DAY})

            master_modules = {
                "box_a": {
                    "active": [("2.5.0", fp1, "d" * 32)],
                    "stale": [("2.5.0", fp2, blob2)],
                }
            }
            master_blobs = {"d" * 32: b"master-wins", blob2: b"stale-blob"}
            (master_dir / mod.ARCHIVE_NAME).write_bytes(mod.serialize_byte_dump(master_modules, master_blobs))
            mod.write_last_used(master_dir, {sk1: t0 - 3 * DAY, sk2: t0 - 8 * DAY})

            snap = tmp / "snap.json"
            run_cli("snapshot", "--kind", "byte-dump", "--dir", str(ci_dir), "--out", str(snap))

            # Warm hit when sk1 is 1d old and sk2 is fresh -> changed=false.
            mod.write_last_used(ci_dir, {sk1: t0 - DAY, sk2: t0 - DAY})
            run_cli("snapshot", "--kind", "byte-dump", "--dir", str(ci_dir), "--out", str(snap))
            touch_warm = tmp / "touch_warm.txt"
            touch_warm.write_text(sk1 + "\n", encoding="utf-8")
            gh_warm = tmp / "gh_warm.txt"
            run_cli(
                "extract",
                "--kind",
                "byte-dump",
                "--dir",
                str(ci_dir),
                "--snapshot",
                str(snap),
                "--touch-file",
                str(touch_warm),
                "--now",
                str(t0),
                "--out",
                str(tmp / "delta_warm"),
                "--github-output",
                str(gh_warm),
            )
            self.assertEqual(parse_github_output(gh_warm)["changed"], "false")

            # Restore aged snapshot, touch sk1, and add sk3 on PR run.
            mod.write_last_used(ci_dir, {sk1: t0 - 3 * DAY, sk2: t0 - 8 * DAY})
            run_cli("snapshot", "--kind", "byte-dump", "--dir", str(ci_dir), "--out", str(snap))
            grown_modules = {
                "box_a": {
                    "active": [("2.5.0", fp1, blob1)],
                    "stale": [("2.5.0", fp2, blob2)],
                    "added": [("2.5.0", fp3, blob3)],
                }
            }
            grown_blobs = {blob1: b"active-blob", blob2: b"stale-blob", blob3: b"added-blob"}
            (ci_dir / mod.ARCHIVE_NAME).write_bytes(mod.serialize_byte_dump(grown_modules, grown_blobs))
            touch_pr = tmp / "touch_pr.txt"
            touch_pr.write_text(sk1 + "\n", encoding="utf-8")

            delta = tmp / "delta"
            gh_ext = tmp / "gh_ext.txt"
            run_cli(
                "extract",
                "--kind",
                "byte-dump",
                "--dir",
                str(ci_dir),
                "--snapshot",
                str(snap),
                "--touch-file",
                str(touch_pr),
                "--now",
                str(t0),
                "--out",
                str(delta),
                "--github-output",
                str(gh_ext),
            )
            self.assertEqual(parse_github_output(gh_ext)["changed"], "true")
            self.assertEqual([p.name for p in delta.iterdir()], [mod.DELTA_ARCHIVE_NAME])
            names = delta_tar_names(delta)
            self.assertIn("prune.json", names)
            self.assertEqual(
                json.loads(delta_tar_read_bytes(delta, "touched-slots.json"))["slots"],
                [sk1],
            )
            d_mods, d_blobs = mod.parse_byte_dump(
                __import__("zlib").decompress(delta_tar_read_bytes(delta, f"data/{mod.ARCHIVE_NAME}"))
            )
            self.assertEqual(list(d_mods["box_a"].keys()), ["added"])
            self.assertEqual(d_blobs, {blob3: b"added-blob"})

            # Merge into master: keeps master's sk1 blob (refreshed to t0), adds sk3, drops sk2 + blob2.
            gh_merge = tmp / "gh_merge.txt"
            run_cli(
                "merge",
                "--kind",
                "byte-dump",
                "--dir",
                str(master_dir),
                "--delta",
                str(delta),
                "--now",
                str(t0),
                "--github-output",
                str(gh_merge),
            )
            self.assertEqual(parse_github_output(gh_merge)["changed"], "true")
            m_mods, m_blobs = mod.read_byte_dump_file(master_dir / mod.ARCHIVE_NAME)
            self.assertIn("active", m_mods["box_a"])
            self.assertIn("added", m_mods["box_a"])
            self.assertNotIn("stale", m_mods["box_a"])
            self.assertEqual(m_blobs["d" * 32], b"master-wins")
            self.assertNotIn(blob2, m_blobs)
            self.assertEqual(m_blobs[blob3], b"added-blob")
            lu = mod.read_last_used(master_dir)
            sk3 = mod.slot_key("box_a", "added", "2.5.0", f"{fp3:032x}")
            self.assertEqual(lu, {sk1: t0, sk3: t0})

    def test_master_prune_byte_dump_removes_unused_and_preserves_touched(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            d = tmp / "dumps"
            d.mkdir()
            t0 = 1_700_000_000
            fp1, fp2 = int("1" * 32, 16), int("2" * 32, 16)
            b1, b2 = "a" * 32, "b" * 32
            (d / mod.ARCHIVE_NAME).write_bytes(
                mod.serialize_byte_dump({"m": {"k1": [("2.5.0", fp1, b1)], "k2": [("2.5.0", fp2, b2)]}}, {b1: b"1", b2: b"2"})
            )
            sk1 = mod.slot_key("m", "k1", "2.5.0", f"{fp1:032x}")
            sk2 = mod.slot_key("m", "k2", "2.5.0", f"{fp2:032x}")
            mod.write_last_used(d, {sk1: t0 - DAY, sk2: t0 - 8 * DAY})

            snap = tmp / "snap.json"
            run_cli("snapshot", "--kind", "byte-dump", "--dir", str(d), "--out", str(snap))
            touch = tmp / "touch.txt"
            touch.write_text(sk1 + "\n", encoding="utf-8")
            gh = tmp / "out.txt"
            run_cli(
                "prune",
                "--kind",
                "byte-dump",
                "--dir",
                str(d),
                "--snapshot",
                str(snap),
                "--touch-file",
                str(touch),
                "--now",
                str(t0),
                "--github-output",
                str(gh),
            )
            self.assertEqual(parse_github_output(gh)["changed"], "true")
            mods, blobs = mod.read_byte_dump_file(d / mod.ARCHIVE_NAME)
            self.assertEqual(list(mods["m"].keys()), ["k1"])
            self.assertEqual(blobs, {b1: b"1"})

    def test_ref_classes_ttl_seeded_extract_and_merge(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            ci_dir = tmp / "ci_ref"
            master_dir = tmp / "master_ref"
            ci_dir.mkdir()
            master_dir.mkdir()

            t0 = 1_700_000_000
            t_old = t0 - 8 * DAY
            t_refreshable = t0 - 3 * DAY

            e_used = "0" * 32
            e_expired = "1" * 32
            e_new = "2" * 32

            for eid, mtime_s in [(e_used, t_refreshable), (e_expired, t_old)]:
                for base in (ci_dir, master_dir):
                    ed = base / eid
                    ed.mkdir()
                    (ed / "classes.json").write_text(eid, encoding="utf-8")
                    (ed / "OK").write_text("", encoding="utf-8")
                    os.utime(ed / "OK", (mtime_s, mtime_s))

            snap = tmp / "snap.json"
            run_cli("snapshot", "--kind", "ref-classes", "--dir", str(ci_dir), "--out", str(snap))

            # Simulate e_used being read (refreshed mtime to t0) and e_new compiled.
            os.utime(ci_dir / e_used / "OK", (t0, t0))
            d_new = ci_dir / e_new
            d_new.mkdir()
            (d_new / "classes.json").write_text(e_new, encoding="utf-8")
            (d_new / "OK").write_text("", encoding="utf-8")
            os.utime(d_new / "OK", (t0, t0))

            delta = tmp / "delta"
            gh_ext = tmp / "ext.txt"
            run_cli(
                "extract",
                "--kind",
                "ref-classes",
                "--dir",
                str(ci_dir),
                "--snapshot",
                str(snap),
                "--now",
                str(t0),
                "--out",
                str(delta),
                "--github-output",
                str(gh_ext),
            )
            self.assertEqual(parse_github_output(gh_ext)["changed"], "true")
            self.assertEqual([p.name for p in delta.iterdir()], [mod.DELTA_ARCHIVE_NAME])
            names = delta_tar_names(delta)
            self.assertIn(f"data/{e_new}/OK", names)
            self.assertNotIn(f"data/{e_used}/OK", names)
            self.assertEqual(json.loads(delta_tar_read_bytes(delta, "touched.json"))["entries"], [e_used])
            self.assertIn("prune.json", names)

            gh_merge = tmp / "merge.txt"
            run_cli(
                "merge",
                "--kind",
                "ref-classes",
                "--dir",
                str(master_dir),
                "--delta",
                str(delta),
                "--now",
                str(t0),
                "--github-output",
                str(gh_merge),
            )
            self.assertEqual(parse_github_output(gh_merge)["changed"], "true")
            self.assertTrue((master_dir / e_used / "OK").is_file())
            self.assertTrue((master_dir / e_new / "OK").is_file())
            self.assertFalse((master_dir / e_expired).exists())
            self.assertEqual(int((master_dir / e_used / "OK").stat().st_mtime), t0)

            # Seeded extract ignores un-read seeded dirs even if >2d old.
            seeded = tmp / "seeded"
            seeded.write_text("", encoding="utf-8")
            os.utime(seeded, (t0 - 1, t0 - 1))
            os.utime(ci_dir / e_used / "OK", (t0 - 3 * DAY, t0 - 3 * DAY))
            run_cli("snapshot", "--kind", "ref-classes", "--dir", str(ci_dir), "--out", str(snap))
            delta_seeded = tmp / "delta_seeded"
            gh_seeded = tmp / "gh_seeded.txt"
            run_cli(
                "extract",
                "--kind",
                "ref-classes",
                "--dir",
                str(ci_dir),
                "--snapshot",
                str(snap),
                "--seeded-marker",
                str(seeded),
                "--now",
                str(t0),
                "--out",
                str(delta_seeded),
                "--github-output",
                str(gh_seeded),
            )
            self.assertEqual(parse_github_output(gh_seeded)["changed"], "true")
            self.assertEqual([p.name for p in delta_seeded.iterdir()], [mod.DELTA_ARCHIVE_NAME])
            seeded_names = delta_tar_names(delta_seeded)
            self.assertIn(f"data/{e_new}/OK", seeded_names)
            self.assertNotIn(f"data/{e_used}/OK", seeded_names)

    def test_ref_classes_merge_rejects_bad_names_and_symlinks(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            master_dir = tmp / "master"
            master_dir.mkdir()

            bad_dir = tmp / "bad_delta"
            (bad_dir / "data" / "not-hex").mkdir(parents=True)
            (bad_dir / "data" / "not-hex" / "OK").write_text("", encoding="utf-8")
            with self.assertRaises(subprocess.CalledProcessError):
                run_cli("merge", "--kind", "ref-classes", "--dir", str(master_dir), "--delta", str(bad_dir))

            sym_dir = tmp / "sym_delta"
            eid = "a" * 32
            (sym_dir / "data" / eid).mkdir(parents=True)
            (sym_dir / "data" / eid / "OK").write_text("", encoding="utf-8")
            (sym_dir / "data" / eid / "link").symlink_to(tmp)
            with self.assertRaises(subprocess.CalledProcessError):
                run_cli("merge", "--kind", "ref-classes", "--dir", str(master_dir), "--delta", str(sym_dir))

            ext_file = tmp / "secret.txt"
            ext_file.write_text("secret", encoding="utf-8")
            sym_file_dir = tmp / "sym_file_delta"
            eid_file = "b" * 32
            (sym_file_dir / "data" / eid_file).mkdir(parents=True)
            (sym_file_dir / "data" / eid_file / "OK").write_text("", encoding="utf-8")
            (sym_file_dir / "data" / eid_file / "leak.txt").symlink_to(ext_file)
            with self.assertRaises(subprocess.CalledProcessError):
                run_cli("merge", "--kind", "ref-classes", "--dir", str(master_dir), "--delta", str(sym_file_dir))
            self.assertFalse((master_dir / eid_file).exists())
            self.assertEqual([p.name for p in master_dir.iterdir() if p.name.startswith(".merge-")], [])

            dangling_target = master_dir / "sub"
            dangling_target.symlink_to(tmp / "nonexistent-dir")
            dir_delta = tmp / "dir_delta"
            (dir_delta / "data" / "sub").mkdir(parents=True)
            (dir_delta / "data" / "sub" / "f.oracle").write_text("x", encoding="utf-8")
            with self.assertRaises(subprocess.CalledProcessError):
                run_cli("merge", "--kind", "dir-files", "--dir", str(master_dir), "--delta", str(dir_delta))

    def test_add_only_byte_dump_merge_writes_last_used_and_recovers_corrupt_and_legacy_target(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            t0 = 1_700_000_000
            fp1, fp2 = int("1" * 32, 16), int("2" * 32, 16)
            b1, b2 = "a" * 32, "b" * 32

            master_dir = tmp / "master"
            master_dir.mkdir()
            (master_dir / mod.ARCHIVE_NAME).write_bytes(
                mod.serialize_byte_dump({"m": {"k1": [("2.5.0", fp1, b1)]}}, {b1: b"one"})
            )
            sk1 = mod.slot_key("m", "k1", "2.5.0", f"{fp1:032x}")
            sk2 = mod.slot_key("m", "k2", "2.5.0", f"{fp2:032x}")
            mod.write_last_used(master_dir, {sk1: t0})

            delta_dir = tmp / "delta"
            (delta_dir / "data").mkdir(parents=True)
            (delta_dir / "data" / mod.ARCHIVE_NAME).write_bytes(
                mod.serialize_byte_dump({"m": {"k2": [("2.5.0", fp2, b2)]}}, {b2: b"two"})
            )
            gh_merge = tmp / "gh_merge.txt"
            run_cli(
                "merge",
                "--kind",
                "byte-dump",
                "--dir",
                str(master_dir),
                "--delta",
                str(delta_dir),
                "--now",
                str(t0),
                "--github-output",
                str(gh_merge),
            )
            self.assertEqual(parse_github_output(gh_merge)["changed"], "true")
            self.assertEqual(mod.read_last_used(master_dir), {sk1: t0, sk2: t0})

            corrupt_dir = tmp / "corrupt"
            corrupt_dir.mkdir()
            (corrupt_dir / mod.ARCHIVE_NAME).write_bytes(b"not-zlib")
            snap = tmp / "corrupt-snap.json"
            run_cli("snapshot", "--kind", "byte-dump", "--dir", str(corrupt_dir), "--out", str(snap))
            self.assertEqual(json.loads(snap.read_text())["slots"], [])
            run_cli(
                "merge",
                "--kind",
                "byte-dump",
                "--dir",
                str(corrupt_dir),
                "--delta",
                str(delta_dir),
                "--now",
                str(t0),
            )
            mods, _ = mod.read_byte_dump_file(corrupt_dir / mod.ARCHIVE_NAME)
            self.assertEqual(list(mods["m"].keys()), ["k2"])

            legacy_raw = (
                f"{mod.HEADER}\n[[m]]\n[k1]\n2.4.20.. {fp1:032x} {b1}\n".encode("utf-8")
                + b"\x00"
                + (1).to_bytes(4, "big")
                + bytes.fromhex(b1)
                + (3).to_bytes(4, "big")
                + b"one"
            )
            legacy_dir = tmp / "legacy"
            legacy_dir.mkdir()
            import zlib

            (legacy_dir / mod.ARCHIVE_NAME).write_bytes(zlib.compress(legacy_raw))
            legacy_snap = tmp / "legacy-snap.json"
            run_cli("snapshot", "--kind", "byte-dump", "--dir", str(legacy_dir), "--out", str(legacy_snap))
            self.assertEqual(json.loads(legacy_snap.read_text())["slots"], [mod.slot_key("m", "k1", "2.4.20", f"{fp1:032x}")])

    def test_seeded_prune_with_zero_kept_entries_does_not_mark_changed(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            d = tmp / "ref"
            eid = "c" * 32
            (d / eid).mkdir(parents=True)
            (d / eid / "OK").write_text("", encoding="utf-8")
            t0 = 1_700_000_000
            os.utime(d / eid / "OK", (t0 - 10, t0 - 10))
            snap = tmp / "snap.json"
            run_cli("snapshot", "--kind", "ref-classes", "--dir", str(d), "--out", str(snap))
            seeded = tmp / "seeded"
            seeded.write_text("", encoding="utf-8")
            os.utime(seeded, (t0 - 1, t0 - 1))
            gh = tmp / "gh.txt"
            run_cli(
                "prune",
                "--kind",
                "ref-classes",
                "--dir",
                str(d),
                "--snapshot",
                str(snap),
                "--seeded-marker",
                str(seeded),
                "--now",
                str(t0),
                "--github-output",
                str(gh),
            )
            self.assertEqual(parse_github_output(gh)["changed"], "false")

    def test_oracle_unhidden_tmp_file_is_ignored(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            d = tmp / "oracle"
            d.mkdir()
            snap = tmp / "snap.json"
            run_cli("snapshot", "--kind", "dir-files", "--dir", str(d), "--out", str(snap))
            (d / "abcd.123.0.tmp").write_text("partial", encoding="utf-8")
            delta = tmp / "delta"
            gh = tmp / "gh.txt"
            run_cli(
                "extract",
                "--kind",
                "dir-files",
                "--dir",
                str(d),
                "--snapshot",
                str(snap),
                "--out",
                str(delta),
                "--github-output",
                str(gh),
            )
            self.assertEqual(parse_github_output(gh)["changed"], "false")

    def test_delta_tar_preserves_special_chars_rejects_unsafe_tar_and_keeps_unpacked_compat(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            ci_dir = tmp / "ci_ref"
            master_dir = tmp / "master_ref"
            ci_dir.mkdir()
            master_dir.mkdir()
            t0 = 1_700_000_000

            snap = tmp / "snap.json"
            run_cli("snapshot", "--kind", "ref-classes", "--dir", str(ci_dir), "--out", str(snap))

            eid = "d" * 32
            special_dir = ci_dir / eid / "main"
            special_dir.mkdir(parents=True)
            (special_dir / 'A"B.class').write_bytes(b"class-bytes")
            (ci_dir / eid / "OK").write_text("", encoding="utf-8")
            os.utime(ci_dir / eid / "OK", (t0, t0))

            delta = tmp / "delta"
            gh_ext = tmp / "ext.txt"
            run_cli(
                "extract",
                "--kind",
                "ref-classes",
                "--dir",
                str(ci_dir),
                "--snapshot",
                str(snap),
                "--now",
                str(t0),
                "--out",
                str(delta),
                "--github-output",
                str(gh_ext),
            )
            self.assertEqual(parse_github_output(gh_ext)["changed"], "true")
            self.assertEqual([p.name for p in delta.iterdir()], [mod.DELTA_ARCHIVE_NAME])

            run_cli("merge", "--kind", "ref-classes", "--dir", str(master_dir), "--delta", str(delta), "--now", str(t0))
            self.assertEqual((master_dir / eid / "main" / 'A"B.class').read_bytes(), b"class-bytes")

            # Legacy unpacked delta directory still merges cleanly.
            unpacked_delta = tmp / "unpacked"
            eid2 = "e" * 32
            (unpacked_delta / "data" / eid2 / "main").mkdir(parents=True)
            (unpacked_delta / "data" / eid2 / "main" / "C.class").write_bytes(b"c")
            (unpacked_delta / "data" / eid2 / "OK").write_text("", encoding="utf-8")
            run_cli(
                "merge",
                "--kind",
                "ref-classes",
                "--dir",
                str(master_dir),
                "--delta",
                str(unpacked_delta),
                "--now",
                str(t0),
            )
            self.assertEqual((master_dir / eid2 / "main" / "C.class").read_bytes(), b"c")

            # Unsafe delta.tar archives must all be rejected.
            bad_cases: list[tuple[str, tarfile.TarInfo, bytes | None]] = []

            sym = tarfile.TarInfo(f"data/{eid}/link")
            sym.type = tarfile.SYMTYPE
            sym.linkname = "/etc/passwd"
            bad_cases.append(("symlink", sym, None))

            lnk = tarfile.TarInfo(f"data/{eid}/hardlink")
            lnk.type = tarfile.LNKTYPE
            lnk.linkname = "/etc/passwd"
            bad_cases.append(("hardlink", lnk, None))

            abs_ti = tarfile.TarInfo("/abs/evil")
            abs_ti.type = tarfile.REGTYPE
            abs_ti.size = 1
            bad_cases.append(("abs", abs_ti, b"x"))

            trav_ti = tarfile.TarInfo("data/../escape")
            trav_ti.type = tarfile.REGTYPE
            trav_ti.size = 1
            bad_cases.append(("trav", trav_ti, b"x"))

            chr_ti = tarfile.TarInfo("data/devchr")
            chr_ti.type = tarfile.CHRTYPE
            bad_cases.append(("chr", chr_ti, None))

            blk_ti = tarfile.TarInfo("data/devblk")
            blk_ti.type = tarfile.BLKTYPE
            bad_cases.append(("blk", blk_ti, None))

            fifo_ti = tarfile.TarInfo("data/fifo")
            fifo_ti.type = tarfile.FIFOTYPE
            bad_cases.append(("fifo", fifo_ti, None))

            bslash_ti = tarfile.TarInfo("data\\..\\escape")
            bslash_ti.type = tarfile.REGTYPE
            bslash_ti.size = 1
            bad_cases.append(("backslash", bslash_ti, b"x"))

            dot_ti = tarfile.TarInfo("./data/x")
            dot_ti.type = tarfile.REGTYPE
            dot_ti.size = 1
            bad_cases.append(("dotseg", dot_ti, b"x"))

            empty_ti = tarfile.TarInfo("data//x")
            empty_ti.type = tarfile.REGTYPE
            empty_ti.size = 1
            bad_cases.append(("emptyseg", empty_ti, b"x"))

            nul_ti = tarfile.TarInfo("data/safe")
            nul_ti.type = tarfile.REGTYPE
            nul_ti.size = 1
            nul_ti.pax_headers = {"path": "data/safe\x00evil"}
            bad_cases.append(("pax_nul", nul_ti, b"x"))

            import io

            for label, info, body in bad_cases:
                bad_delta = tmp / f"bad_{label}"
                bad_delta.mkdir()
                with tarfile.open(bad_delta / mod.DELTA_ARCHIVE_NAME, "w") as tf:
                    tf.addfile(info, io.BytesIO(body) if body is not None else None)
                with self.assertRaises(subprocess.CalledProcessError, msg=label):
                    run_cli("merge", "--kind", "dir-files", "--dir", str(master_dir), "--delta", str(bad_delta))

            # Duplicate and file/dir conflicting members in delta.tar must fail consistently.
            dup_delta = tmp / "dup_delta"
            dup_delta.mkdir()
            with tarfile.open(dup_delta / mod.DELTA_ARCHIVE_NAME, "w") as tf:
                f1 = tarfile.TarInfo("data/f.txt")
                f1.size = 1
                f2 = tarfile.TarInfo("data/f.txt")
                f2.size = 1
                tf.addfile(f1, io.BytesIO(b"a"))
                tf.addfile(f2, io.BytesIO(b"b"))
            with self.assertRaises(subprocess.CalledProcessError):
                run_cli("merge", "--kind", "dir-files", "--dir", str(master_dir), "--delta", str(dup_delta))

            dir_after_file = tmp / "dir_after_file"
            dir_after_file.mkdir()
            with tarfile.open(dir_after_file / mod.DELTA_ARCHIVE_NAME, "w") as tf:
                f1 = tarfile.TarInfo("data/sub")
                f1.size = 1
                d2 = tarfile.TarInfo("data/sub")
                d2.type = tarfile.DIRTYPE
                tf.addfile(f1, io.BytesIO(b"a"))
                tf.addfile(d2)
            with self.assertRaises(subprocess.CalledProcessError):
                run_cli("merge", "--kind", "dir-files", "--dir", str(master_dir), "--delta", str(dir_after_file))

            # Symlinked delta.tar must be refused.
            sym_tar_delta = tmp / "sym_tar_delta"
            sym_tar_delta.mkdir()
            (sym_tar_delta / mod.DELTA_ARCHIVE_NAME).symlink_to(delta / mod.DELTA_ARCHIVE_NAME)
            with self.assertRaises(subprocess.CalledProcessError):
                run_cli("merge", "--kind", "ref-classes", "--dir", str(master_dir), "--delta", str(sym_tar_delta))

            # Case-only sibling filenames round-trip cleanly on case-sensitive filesystems.
            probe = tmp / "CaseProbe"
            probe.write_text("", encoding="utf-8")
            if not (tmp / "caseprobe").exists():
                eid_case = "f" * 32
                case_dir = ci_dir / eid_case / "main"
                case_dir.mkdir(parents=True)
                (case_dir / "Foo.class").write_bytes(b"upper")
                (case_dir / "foo.class").write_bytes(b"lower")
                (ci_dir / eid_case / "OK").write_text("", encoding="utf-8")
                os.utime(ci_dir / eid_case / "OK", (t0 + 1, t0 + 1))
                delta_case = tmp / "delta_case"
                run_cli(
                    "extract",
                    "--kind",
                    "ref-classes",
                    "--dir",
                    str(ci_dir),
                    "--snapshot",
                    str(snap),
                    "--now",
                    str(t0),
                    "--out",
                    str(delta_case),
                )
                run_cli("merge", "--kind", "ref-classes", "--dir", str(master_dir), "--delta", str(delta_case), "--now", str(t0))
                self.assertEqual((master_dir / eid_case / "main" / "Foo.class").read_bytes(), b"upper")
                self.assertEqual((master_dir / eid_case / "main" / "foo.class").read_bytes(), b"lower")

    def test_klib_references_and_dir_files_ttl_and_ignore_tmp(self) -> None:
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            ci_dir = tmp / "ci_klib"
            master_dir = tmp / "master_klib"
            ci_dir.mkdir()
            master_dir.mkdir()

            t0 = 1_700_000_000
            for base in (ci_dir, master_dir):
                (base / "aaa.zip").write_bytes(b"zip-a")
                os.utime(base / "aaa.zip", (t0 - 8 * DAY, t0 - 8 * DAY))

            snap = tmp / "snap.json"
            run_cli("snapshot", "--kind", "klib-references", "--dir", str(ci_dir), "--out", str(snap))

            (ci_dir / "bbb.zip").write_bytes(b"zip-b")
            os.utime(ci_dir / "bbb.zip", (t0, t0))
            (ci_dir / ".staging.tmp").write_bytes(b"ignore")
            fp = int("f" * 32, 16)
            blob = "e" * 32
            (ci_dir / mod.ARCHIVE_NAME).write_bytes(
                mod.serialize_byte_dump({"wasm": {"t": [("2.5.0", fp, blob)]}}, {blob: b"wasm-out"})
            )

            delta = tmp / "delta"
            gh_ext = tmp / "ext.txt"
            run_cli(
                "extract",
                "--kind",
                "klib-references",
                "--dir",
                str(ci_dir),
                "--snapshot",
                str(snap),
                "--now",
                str(t0),
                "--out",
                str(delta),
                "--github-output",
                str(gh_ext),
            )
            self.assertEqual(parse_github_output(gh_ext)["changed"], "true")
            self.assertEqual([p.name for p in delta.iterdir()], [mod.DELTA_ARCHIVE_NAME])
            names = delta_tar_names(delta)
            self.assertIn("data/bbb.zip", names)
            self.assertNotIn("data/aaa.zip", names)
            self.assertNotIn("data/.staging.tmp", names)
            self.assertIn(f"data/{mod.ARCHIVE_NAME}", names)
            self.assertIn("prune.json", names)

            gh_merge = tmp / "merge.txt"
            run_cli(
                "merge",
                "--kind",
                "klib-references",
                "--dir",
                str(master_dir),
                "--delta",
                str(delta),
                "--now",
                str(t0),
                "--github-output",
                str(gh_merge),
            )
            self.assertEqual(parse_github_output(gh_merge)["changed"], "true")
            self.assertFalse((master_dir / "aaa.zip").exists())
            self.assertEqual((master_dir / "bbb.zip").read_bytes(), b"zip-b")
            mods, _ = mod.read_byte_dump_file(master_dir / mod.ARCHIVE_NAME)
            self.assertEqual(mods["wasm"]["t"], [("2.5.0", fp, blob)])

    def test_classify_artifacts_strict_allowlist_and_paginated_list(self) -> None:
        h = "a" * 64
        payload = [
            {
                "artifacts": [
                    {"id": 1, "name": "kotlinc-cache-delta-kotlin-toolchain-oracle", "expired": False},
                    {"id": 2, "name": "kotlinc-cache-delta-recorded-kotlinc-bytes-2.5.0", "expired": False},
                    {"id": 3, "name": "kotlinc-cache-delta-recorded-kotlinc-bytes-conformance-2.4.21", "expired": False},
                    {"id": 4, "name": "kotlinc-cache-delta-recorded-kotlinc-native-bytes-2.5.0", "expired": False},
                ]
            },
            {
                "artifacts": [
                    {"id": 5, "name": "kotlinc-cache-delta-box-reference-classes-2.5.0", "expired": False},
                    {"id": 6, "name": "kotlinc-cache-delta-box-reference-classes-wasm-js-2.5.0", "expired": False},
                    {"id": 7, "name": f"kotlinc-cache-delta-box-klib-references-{h}-Linux-X64-native-2.4.21", "expired": False},
                    {"id": 8, "name": "kotlinc-cache-delta-unknown-prefix", "expired": False},
                    {"id": 9, "name": "kotlinc-cache-delta-kotlin-toolchain-oracle", "expired": True},
                    {"id": 10, "name": "e2e-failures", "expired": False},
                ]
            },
        ]
        with tempfile.TemporaryDirectory() as tmp_str:
            tmp = Path(tmp_str)
            inp = tmp / "artifacts.json"
            out = tmp / "gh_out.txt"
            inp.write_text(json.dumps(payload), encoding="utf-8")
            run_cli("classify-artifacts", "--input", str(inp), "--github-output", str(out))
            parsed = parse_github_output(out)
            self.assertEqual(parsed["has_deltas"], "true")
            entries = json.loads(parsed["entries"])
            self.assertEqual(len(entries), 7)
            by_name = {e["artifact"]: e for e in entries}
            self.assertEqual(by_name["kotlinc-cache-delta-recorded-kotlinc-bytes-2.5.0"]["kind"], "byte-dump")
            self.assertEqual(by_name["kotlinc-cache-delta-recorded-kotlinc-bytes-conformance-2.4.21"]["prefix"], "recorded-kotlinc-bytes-conformance-2.4.21-")
            self.assertEqual(by_name[f"kotlinc-cache-delta-box-klib-references-{h}-Linux-X64-native-2.4.21"]["path"], "target/cache/klib-references")
            self.assertNotIn("kotlinc-cache-delta-unknown-prefix", by_name)

    def test_workflows_align_with_incremental_kotlinc_cache(self) -> None:
        ci = (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8")
        sync_wf = ROOT / ".github/workflows/kotlinc-cache.yml"
        self.assertTrue(sync_wf.is_file(), "missing .github/workflows/kotlinc-cache.yml")
        sync_text = sync_wf.read_text(encoding="utf-8")
        self.assertIn("branches: ['mq/**']", sync_text)
        self.assertIn("id: save", sync_text)
        self.assertIn("steps.save.outcome == 'success'", sync_text)
        self.assertIn("github.event.workflow_run.head_repository.full_name == github.repository", sync_text)
        self.assertIn("scripts/kotlinc-cache-delta.py classify-artifacts", sync_text)
        self.assertIn("scripts/kotlinc-cache-delta.py merge", sync_text)
        self.assertIn("--max-age-days 7", sync_text)
        # Pruning via legacy single-process PRUNE flag must stay off; dead mode steps removed.
        self.assertIn('KRUSTY_CLASS_DUMP_PRUNE: "0"', ci)
        self.assertNotIn("id: recorded-mode", ci)
        self.assertNotIn("id: native-recording-mode", ci)
        self.assertIn("steps.box-references.outputs.cache-matched-key != ''", ci)
        # All delta upload names must start with the expected prefix, overwrite, and run under always().
        self.assertIn("name: kotlinc-cache-delta-kotlin-toolchain-oracle", ci)
        self.assertIn("name: kotlinc-cache-delta-recorded-kotlinc-bytes-${{ steps.max-version.outputs.version }}", ci)
        self.assertIn("name: kotlinc-cache-delta-recorded-kotlinc-bytes-conformance-${{ matrix.version }}", ci)
        self.assertIn("name: kotlinc-cache-delta-recorded-kotlinc-native-bytes-${{ matrix.version }}", ci)
        self.assertIn("name: kotlinc-cache-delta-${{ env.BOX_REFERENCES }}", ci)
        self.assertIn("name: kotlinc-cache-delta-box-klib-references-", ci)
        self.assertIn("KRUSTY_CLASS_DUMP_TOUCH_FILE:", ci)

        def blocks_for(step_prefix: str) -> list[str]:
            out = []
            start = 0
            needle = f"- name: {step_prefix}"
            while True:
                idx = ci.find(needle, start)
                if idx < 0:
                    break
                nxt = ci.find("\n      - ", idx + len(needle))
                out.append(ci[idx : (nxt if nxt > 0 else len(ci))])
                start = idx + len(needle)
            self.assertGreater(len(out), 0, f"missing step {step_prefix}")
            return out

        for step_name in (
            "prune Kotlin Toolchain oracle cache",
            "save Kotlin Toolchain oracle output",
            "prune recorded kotlinc bytes",
            "save recorded kotlinc bytes",
            "prune recorded kotlinc-native bytes",
            "save recorded kotlinc-native bytes",
            "prune KLIB box reference bytes",
            "save KLIB box reference bytes",
            "prune kotlinc box references",
            "save kotlinc box references",
        ):
            for block in blocks_for(step_name):
                self.assertIn("!cancelled()", block, f"missing !cancelled() in {step_name}")

        for step_name in (
            "extract Kotlin Toolchain oracle cache delta",
            "upload Kotlin Toolchain oracle cache delta",
            "extract recorded kotlinc bytes delta",
            "upload recorded kotlinc bytes delta",
            "extract recorded kotlinc-native bytes delta",
            "upload recorded kotlinc-native bytes delta",
            "extract KLIB box reference bytes delta",
            "upload KLIB box reference bytes delta",
            "extract kotlinc box references delta",
            "upload kotlinc box references delta",
        ):
            for block in blocks_for(step_name):
                self.assertIn("always()", block, f"missing always() in {step_name}")
                if step_name.startswith("upload "):
                    self.assertIn("overwrite: true", block, f"missing overwrite: true in {step_name}")


if __name__ == "__main__":
    unittest.main()

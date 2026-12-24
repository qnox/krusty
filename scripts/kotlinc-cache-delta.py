#!/usr/bin/env python3
"""Snapshot, extract, prune, merge, and classify incremental kotlinc output caches for CI."""

from __future__ import annotations

import argparse
import json
import os
import re
import shutil
import sys
import tarfile
import tempfile
import time
import zlib
from pathlib import Path, PurePosixPath

ARCHIVE_NAME = "recorded-bytes.zz"
DELTA_ARCHIVE_NAME = "delta.tar"
LAST_USED_NAME = "last-used.json"
HEADER = (
    "# kotlinc outputs keyed by exact compiler version. RC tags use a separate slot.\n"
    "# A snapshot compiler never uses this file.\n"
)
# One per published entry: a compile, or a failure that is the case's own (see
# tests/box_reference_classes/reference_verdict.rs).
MARKERS = ("OK", "REJECTED", "REFUSED", "JAVAC_REFUSED")
HEX32_RE = re.compile(r"^[0-9a-f]{32}$")
VERSION_RE = re.compile(r"^[0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9._-]+)?$")

ARTIFACT_PREFIX = "kotlinc-cache-delta-"
DAY_SECONDS = 86_400


def slot_key(module: str, key: str, ver_tok: str, fp_hex: str) -> str:
    return f"{module}\t{key}\t{ver_tok}\t{fp_hex}"


def parse_slot_key(text: str) -> tuple[str, str, str, str] | None:
    parts = text.split("\t")
    if len(parts) != 4:
        return None
    module, key, ver_tok, fp_hex = parts
    if parse_version_token(ver_tok) is None or not HEX32_RE.fullmatch(fp_hex):
        return None
    return module, key, ver_tok, fp_hex


def read_touch_file(path_str: str | None) -> set[str]:
    if not path_str:
        return set()
    p = Path(path_str)
    if not p.is_file():
        return set()
    touched: set[str] = set()
    for line in p.read_text(encoding="utf-8", errors="replace").splitlines():
        line = line.strip()
        if not line:
            continue
        parsed = parse_slot_key(line)
        if parsed is not None:
            touched.add(slot_key(*parsed))
    return touched


def read_last_used(root: Path) -> dict[str, int]:
    path = root / LAST_USED_NAME
    if not path.is_file():
        return {}
    try:
        payload = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {}
    slots = payload.get("slots", {})
    if not isinstance(slots, dict):
        return {}
    out: dict[str, int] = {}
    for k, v in slots.items():
        if isinstance(k, str) and isinstance(v, int) and parse_slot_key(k) is not None:
            out[k] = v
    return out


def write_last_used(root: Path, slots: dict[str, int]) -> None:
    root.mkdir(parents=True, exist_ok=True)
    tmp = root / f".{LAST_USED_NAME}.{os.getpid()}.tmp"
    tmp.write_text(json.dumps({"slots": slots}, sort_keys=True, separators=(",", ":")), encoding="utf-8")
    tmp.replace(root / LAST_USED_NAME)


def parse_version_token(token: str) -> tuple[bool, tuple[int, int, int], str] | None:
    is_rc = token.endswith("-RC")
    raw = token[:-3] if is_rc else token
    parts = raw.split(".")
    if len(parts) != 3:
        return None
    try:
        major, minor, patch = int(parts[0]), int(parts[1]), int(parts[2])
    except ValueError:
        return None
    if major < 0 or minor < 0 or patch < 0:
        return None
    canonical = f"{major}.{minor}.{patch}-RC" if is_rc else f"{major}.{minor}.{patch}"
    return (is_rc, (major, minor, patch), canonical)


def parse_entry_versions(token: str, *, allow_legacy_ranges: bool) -> list[str] | None:
    if ".." not in token:
        parsed = parse_version_token(token)
        return [parsed[2]] if parsed is not None else None
    if not allow_legacy_ranges:
        return None
    lo_token, hi_token = token.split("..", 1)
    lo = parse_version_token(lo_token)
    if lo is None:
        return None
    if not hi_token:
        return [lo[2]]
    hi = parse_version_token(hi_token)
    if hi is None or hi[0] != lo[0] or hi[1] < lo[1]:
        return None
    versions = [lo[2]]
    if hi[2] != lo[2]:
        versions.append(hi[2])
    return versions


def parse_byte_dump(
    raw: bytes, *, allow_legacy_ranges: bool = False
) -> tuple[dict[str, dict[str, list[tuple[str, int, str]]]], dict[str, bytes]]:
    split = raw.find(b"\x00")
    if split < 0:
        raise ValueError("missing archive separator")
    text = raw[:split].decode("utf-8")
    modules: dict[str, dict[str, list[tuple[str, int, str]]]] = {}
    current_module: str | None = None
    current_key: str | None = None
    for line in text.splitlines():
        if not line or line.startswith("#"):
            continue
        if line.startswith("[[") and line.endswith("]]"):
            current_module = line[2:-2]
            modules.setdefault(current_module, {})
            current_key = None
            continue
        if line.startswith("[") and line.endswith("]"):
            if current_module is None:
                raise ValueError(f"key outside module: {line}")
            current_key = line[1:-1]
            modules[current_module].setdefault(current_key, [])
            continue
        parts = line.split()
        if len(parts) != 3 or current_module is None or current_key is None:
            raise ValueError(f"malformed archive line: {line!r}")
        ver_tok, fp_hex, blob_hex = parts
        versions = parse_entry_versions(ver_tok, allow_legacy_ranges=allow_legacy_ranges)
        if versions is None or not HEX32_RE.fullmatch(fp_hex) or not HEX32_RE.fullmatch(blob_hex):
            raise ValueError(f"invalid entry metadata: {line!r}")
        fp_int = int(fp_hex, 16)
        for ver in versions:
            modules[current_module][current_key].append((ver, fp_int, blob_hex))

    offset = split + 1
    if offset + 4 > len(raw):
        raise ValueError("truncated blob count")
    blob_count = int.from_bytes(raw[offset : offset + 4], "big")
    offset += 4
    blobs: dict[str, bytes] = {}
    for _ in range(blob_count):
        if offset + 20 > len(raw):
            raise ValueError("truncated blob header")
        blob_id = raw[offset : offset + 16].hex()
        offset += 16
        blob_len = int.from_bytes(raw[offset : offset + 4], "big")
        offset += 4
        if offset + blob_len > len(raw):
            raise ValueError("truncated blob payload")
        blobs[blob_id] = raw[offset : offset + blob_len]
        offset += blob_len
    if offset != len(raw):
        raise ValueError("trailing bytes in byte-dump archive")

    for entries in modules.values():
        for recs in entries.values():
            for _, _, blob_hex in recs:
                if blob_hex not in blobs:
                    raise ValueError(f"missing referenced blob {blob_hex}")
    return modules, blobs


def entry_sort_key(rec: tuple[str, int, str]) -> tuple[bool, tuple[int, int, int], int]:
    ver_tok, fp_int, _ = rec
    parsed = parse_version_token(ver_tok)
    assert parsed is not None
    return (parsed[0], parsed[1], fp_int)


def serialize_byte_dump(
    modules: dict[str, dict[str, list[tuple[str, int, str]]]],
    blobs: dict[str, bytes],
) -> bytes:
    referenced: set[str] = set()
    nonempty_modules: dict[str, dict[str, list[tuple[str, int, str]]]] = {}
    for module in sorted(modules):
        kept_keys = {k: recs for k, recs in modules[module].items() if recs}
        if not kept_keys:
            continue
        nonempty_modules[module] = kept_keys
        for recs in kept_keys.values():
            for _, _, blob_hex in recs:
                referenced.add(blob_hex)
    kept_blobs = {k: blobs[k] for k in sorted(referenced) if k in blobs}

    lines = [HEADER.rstrip("\n")]
    for module in sorted(nonempty_modules):
        entries = nonempty_modules[module]
        lines.append("")
        lines.append(f"[[{module}]]")
        for key in sorted(entries):
            lines.append(f"[{key}]")
            ordered = sorted(entries[key], key=entry_sort_key)
            for ver_tok, fp_int, blob_hex in ordered:
                lines.append(f"{ver_tok} {fp_int:032x} {blob_hex}")
    text_bytes = ("\n".join(lines) + "\n").encode("utf-8")

    out = bytearray(text_bytes)
    out.append(0)
    out.extend(len(kept_blobs).to_bytes(4, "big"))
    for blob_hex, payload in kept_blobs.items():
        out.extend(bytes.fromhex(blob_hex))
        out.extend(len(payload).to_bytes(4, "big"))
        out.extend(payload)
    return zlib.compress(bytes(out), level=9)


def read_byte_dump_file(
    path: Path, *, allow_legacy_ranges: bool = False
) -> tuple[dict[str, dict[str, list[tuple[str, int, str]]]], dict[str, bytes]]:
    compressed = path.read_bytes()
    raw = zlib.decompress(compressed)
    return parse_byte_dump(raw, allow_legacy_ranges=allow_legacy_ranges)


def try_read_target_byte_dump(
    path: Path,
) -> tuple[dict[str, dict[str, list[tuple[str, int, str]]]], dict[str, bytes]]:
    if not path.is_file():
        return {}, {}
    try:
        return read_byte_dump_file(path, allow_legacy_ranges=True)
    except (OSError, zlib.error, UnicodeDecodeError, ValueError) as exc:
        print(f"warning: ignoring unreadable {path}: {exc}", file=sys.stderr)
        return {}, {}


def byte_dump_slot_keys(modules: dict[str, dict[str, list[tuple[str, int, str]]]]) -> set[str]:
    slots: set[str] = set()
    for module, entries in modules.items():
        for key, recs in entries.items():
            for ver_tok, fp_int, _ in recs:
                slots.add(slot_key(module, key, ver_tok, f"{fp_int:032x}"))
    return slots


def is_safe_relative(rel: Path) -> bool:
    return not rel.is_absolute() and ".." not in rel.parts and len(rel.parts) > 0


def ensure_no_symlink_components(base: Path, target: Path) -> None:
    rel = target.relative_to(base)
    cur = base
    for part in rel.parts:
        cur = cur / part
        if cur.is_symlink():
            raise ValueError(f"refusing symlink path component: {cur}")


def validate_tree_no_symlinks(root: Path) -> None:
    if root.is_symlink():
        raise ValueError(f"refusing symlink in tree: {root}")
    for dirpath, dirnames, filenames in os.walk(root, followlinks=False):
        dp = Path(dirpath)
        for name in dirnames + filenames:
            p = dp / name
            if p.is_symlink():
                raise ValueError(f"refusing symlink in tree: {p}")


def is_ignored_cache_file(name: str, ignore_names: set[str]) -> bool:
    return name in ignore_names or name.endswith(".tmp")


def list_dir_mtimes(root: Path, ignore_names: set[str] | None = None) -> dict[str, int]:
    files: dict[str, int] = {}
    if not root.is_dir():
        return files
    ignore_names = ignore_names or set()
    for p in sorted(root.rglob("*")):
        if p.is_symlink():
            continue
        if p.is_file():
            rel = p.relative_to(root).as_posix()
            if is_ignored_cache_file(p.name, ignore_names):
                continue
            files[rel] = p.stat().st_mtime_ns
    return files


def list_ref_class_entries(root: Path) -> dict[str, int]:
    """Return mapping of hex fingerprint dir -> published marker mtime_ns."""
    out: dict[str, int] = {}
    if not root.is_dir():
        return out
    for child in sorted(root.iterdir()):
        if child.is_symlink() or not child.is_dir() or not HEX32_RE.fullmatch(child.name):
            continue
        for marker_name in MARKERS:
            marker = child / marker_name
            if marker.is_file() and not marker.is_symlink():
                out[child.name] = marker.stat().st_mtime_ns
                break
    return out


def remove_empty_parent_dirs(path: Path, stop_at: Path) -> None:
    cur = path.parent
    while cur != stop_at and cur.is_dir():
        try:
            cur.rmdir()
        except OSError:
            break
        cur = cur.parent


def write_github_output(path_str: str | None, pairs: dict[str, str]) -> None:
    if not path_str:
        return
    with Path(path_str).open("a", encoding="utf-8") as f:
        for k, v in pairs.items():
            f.write(f"{k}={v}\n")


def current_now(args: argparse.Namespace) -> int:
    return int(args.now) if args.now is not None else int(time.time())


def cmd_snapshot(args: argparse.Namespace) -> None:
    root = Path(args.dir)
    kind = args.kind
    data: dict[str, object] = {"kind": kind}
    if kind == "byte-dump":
        archive = root / ARCHIVE_NAME
        slots = sorted(byte_dump_slot_keys(try_read_target_byte_dump(archive)[0]))
        data["slots"] = slots
        data["last_used"] = {k: v for k, v in read_last_used(root).items() if k in set(slots)}
    elif kind == "ref-classes":
        data["entries"] = list_ref_class_entries(root)
    elif kind == "klib-references":
        data["files"] = list_dir_mtimes(root, ignore_names={ARCHIVE_NAME, LAST_USED_NAME})
        archive = root / ARCHIVE_NAME
        slots = sorted(byte_dump_slot_keys(try_read_target_byte_dump(archive)[0]))
        data["slots"] = slots
        data["last_used"] = {k: v for k, v in read_last_used(root).items() if k in set(slots)}
    elif kind == "dir-files":
        data["files"] = list_dir_mtimes(root)
    else:
        raise SystemExit(f"unsupported kind: {kind}")

    out_path = Path(args.out)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(data, sort_keys=True), encoding="utf-8")


def extract_byte_dump_delta(
    root: Path,
    snapshot: dict[str, object],
    touched_slots: set[str],
    out_data: Path,
    now_s: int,
    refresh_after_s: int,
    max_age_s: int,
) -> tuple[bool, list[str], bool]:
    archive = root / ARCHIVE_NAME
    if not archive.is_file():
        return False, [], False
    modules, blobs = try_read_target_byte_dump(archive)
    if not modules and not blobs:
        return False, [], False
    known = set(snapshot.get("slots", []))
    prev_last_used: dict[str, int] = dict(snapshot.get("last_used", {}))
    disk_last_used = read_last_used(root)

    delta_modules: dict[str, dict[str, list[tuple[str, int, str]]]] = {}
    stale_touched: list[str] = []
    has_expired = False
    added = False

    for module, entries in modules.items():
        for key, recs in entries.items():
            for ver_tok, fp_int, blob_hex in recs:
                sk = slot_key(module, key, ver_tok, f"{fp_int:032x}")
                if sk not in known:
                    delta_modules.setdefault(module, {}).setdefault(key, []).append(
                        (ver_tok, fp_int, blob_hex)
                    )
                    added = True
                else:
                    last_ts = prev_last_used.get(sk, disk_last_used.get(sk, now_s))
                    if sk in touched_slots:
                        if now_s - last_ts >= refresh_after_s:
                            stale_touched.append(sk)
                    elif now_s - last_ts > max_age_s:
                        has_expired = True

    if added:
        out_data.mkdir(parents=True, exist_ok=True)
        (out_data / ARCHIVE_NAME).write_bytes(serialize_byte_dump(delta_modules, blobs))
    return added, sorted(stale_touched), has_expired


def extract_dir_file_delta(
    root: Path,
    snap_mtimes: dict[str, int],
    curr_mtimes: dict[str, int],
    out_data: Path,
    now_ns: int,
    refresh_after_ns: int,
    max_age_ns: int,
) -> tuple[bool, list[str], bool]:
    added = False
    stale_touched: list[str] = []
    has_expired = False
    for rel, mtime_ns in sorted(curr_mtimes.items()):
        if rel not in snap_mtimes:
            src = root / rel
            dst = out_data / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(src, dst)
            added = True
        else:
            prev_ns = snap_mtimes[rel]
            if mtime_ns > prev_ns:
                if now_ns - prev_ns >= refresh_after_ns:
                    stale_touched.append(rel)
            elif now_ns - mtime_ns > max_age_ns:
                has_expired = True
    return added, stale_touched, has_expired


def pack_delta_archive(stage_root: Path, archive_path: Path) -> None:
    validate_tree_no_symlinks(stage_root)
    archive_path.parent.mkdir(parents=True, exist_ok=True)
    tmp = archive_path.parent / f".{archive_path.name}.{os.getpid()}.tmp"
    try:
        items = sorted(stage_root.rglob("*"), key=lambda p: p.relative_to(stage_root).as_posix())
        with tarfile.open(tmp, "w") as tf:
            for item in items:
                if item.is_symlink():
                    raise ValueError(f"refusing symlink in delta archive: {item}")
                if not (item.is_dir() or item.is_file()):
                    raise ValueError(f"refusing non-regular tar entry: {item}")
                rel = item.relative_to(stage_root).as_posix()
                # Reset inode cache so hardlinked files always emit as regular entries.
                tf.inodes.clear()
                tf.add(item, arcname=rel, recursive=False)
        tmp.replace(archive_path)
    finally:
        if tmp.is_symlink() or tmp.is_file():
            tmp.unlink()


def unpack_delta_archive(archive_path: Path, dest_dir: Path) -> None:
    dest_dir.mkdir(parents=True, exist_ok=True)
    seen_paths: set[str] = set()
    with tarfile.open(archive_path, "r:") as tf:
        for member in tf.getmembers():
            is_regular = member.type in (tarfile.REGTYPE, tarfile.AREGTYPE) and not member.issparse()
            if not (is_regular or member.isdir()):
                raise ValueError(f"refusing unsupported tar member type: {member.name!r}")
            raw_name = member.name[:-1] if member.isdir() and member.name.endswith("/") else member.name
            if not raw_name or "\x00" in raw_name or "\\" in raw_name or raw_name.startswith("/"):
                raise ValueError(f"unsafe tar member path: {member.name!r}")
            rel = PurePosixPath(raw_name)
            segments = raw_name.split("/")
            if rel.is_absolute() or ".." in rel.parts or len(rel.parts) == 0 or any(
                seg in ("", ".", "..") for seg in segments
            ):
                raise ValueError(f"unsafe tar member path: {member.name!r}")
            if raw_name in seen_paths:
                raise ValueError(f"duplicate tar member path: {member.name!r}")
            seen_paths.add(raw_name)
            dst = dest_dir.joinpath(*segments)
            ensure_no_symlink_components(dest_dir, dst)
            if member.isdir():
                if dst.is_symlink() or (dst.exists() and not dst.is_dir()):
                    raise ValueError(f"conflicting tar member path: {member.name!r}")
                dst.mkdir(parents=True, exist_ok=True)
                continue
            if dst.exists() or dst.is_symlink():
                raise ValueError(f"conflicting tar member path: {member.name!r}")
            dst.parent.mkdir(parents=True, exist_ok=True)
            src_f = tf.extractfile(member)
            if src_f is None:
                raise ValueError(f"unreadable tar file member: {member.name!r}")
            with src_f, dst.open("wb") as out_f:
                shutil.copyfileobj(src_f, out_f)
            if member.mtime > 0:
                mtime_ns = int(member.mtime * 1_000_000_000)
                os.utime(dst, ns=(mtime_ns, mtime_ns))


def cmd_extract(args: argparse.Namespace) -> None:
    root = Path(args.dir)
    snapshot = json.loads(Path(args.snapshot).read_text(encoding="utf-8"))
    if snapshot.get("kind") != args.kind:
        raise SystemExit(f"snapshot kind mismatch: {snapshot.get('kind')} != {args.kind}")
    now_s = current_now(args)
    now_ns = now_s * 1_000_000_000
    refresh_after_s = args.refresh_after_days * DAY_SECONDS
    refresh_after_ns = refresh_after_s * 1_000_000_000
    max_age_s = args.max_age_days * DAY_SECONDS
    max_age_ns = max_age_s * 1_000_000_000

    out_root = Path(args.out)
    if out_root.exists():
        shutil.rmtree(out_root)
    touched_slots_file = read_touch_file(args.touch_file)

    changed = False
    stale_items: list[str] = []
    stale_slots: list[str] = []
    need_prune = False

    with tempfile.TemporaryDirectory() as stage_str:
        stage_root = Path(stage_str)
        out_data = stage_root / "data"

        if args.kind == "byte-dump":
            added, stale_slots, need_prune = extract_byte_dump_delta(
                root, snapshot, touched_slots_file, out_data, now_s, refresh_after_s, max_age_s
            )
            changed = added or bool(stale_slots) or need_prune
        elif args.kind == "ref-classes":
            snap_entries: dict[str, int] = dict(snapshot.get("entries", {}))
            curr_entries = list_ref_class_entries(root)
            seeded_ns: int | None = None
            if args.seeded_marker and Path(args.seeded_marker).exists():
                seeded_ns = Path(args.seeded_marker).stat().st_mtime_ns
            to_copy: list[str] = []
            for entry_id, marker_ns in curr_entries.items():
                if seeded_ns is not None:
                    if marker_ns > seeded_ns:
                        to_copy.append(entry_id)
                elif entry_id not in snap_entries:
                    to_copy.append(entry_id)
                else:
                    prev_ns = snap_entries[entry_id]
                    if marker_ns > prev_ns:
                        if now_ns - prev_ns >= refresh_after_ns:
                            stale_items.append(entry_id)
                    elif now_ns - marker_ns > max_age_ns:
                        need_prune = True
            if to_copy:
                out_data.mkdir(parents=True, exist_ok=True)
                for entry_id in to_copy:
                    src = root / entry_id
                    dst = out_data / entry_id
                    validate_tree_no_symlinks(src)
                    shutil.copytree(src, dst, symlinks=True)
                    for tmp in dst.rglob("*.tmp"):
                        if tmp.name.startswith("."):
                            tmp.unlink()
                changed = True
            changed = changed or bool(stale_items) or need_prune
        elif args.kind == "klib-references":
            snap_files: dict[str, int] = dict(snapshot.get("files", {}))
            curr_files = list_dir_mtimes(root, ignore_names={ARCHIVE_NAME, LAST_USED_NAME})
            f_added, stale_items, f_prune = extract_dir_file_delta(
                root, snap_files, curr_files, out_data, now_ns, refresh_after_ns, max_age_ns
            )
            s_added, stale_slots, s_prune = extract_byte_dump_delta(
                root, snapshot, touched_slots_file, out_data, now_s, refresh_after_s, max_age_s
            )
            need_prune = f_prune or s_prune
            changed = f_added or s_added or bool(stale_items) or bool(stale_slots) or need_prune
        elif args.kind == "dir-files":
            snap_files = dict(snapshot.get("files", {}))
            curr_files = list_dir_mtimes(root)
            f_added, stale_items, need_prune = extract_dir_file_delta(
                root, snap_files, curr_files, out_data, now_ns, refresh_after_ns, max_age_ns
            )
            changed = f_added or bool(stale_items) or need_prune
        else:
            raise SystemExit(f"unsupported kind: {args.kind}")

        if changed:
            if stale_items:
                (stage_root / "touched.json").write_text(
                    json.dumps({"entries": sorted(stale_items)}, separators=(",", ":")), encoding="utf-8"
                )
            if stale_slots:
                (stage_root / "touched-slots.json").write_text(
                    json.dumps({"slots": sorted(stale_slots)}, separators=(",", ":")), encoding="utf-8"
                )
            if need_prune:
                (stage_root / "prune.json").write_text('{"prune":true}\n', encoding="utf-8")
            pack_delta_archive(stage_root, out_root / DELTA_ARCHIVE_NAME)

    write_github_output(args.github_output, {"changed": "true" if changed else "false"})


def sync_byte_dump_state(
    root: Path,
    delta_archive: Path | None,
    touched_slots: set[str],
    snapshot_slots: set[str] | None,
    now_s: int,
    refresh_after_s: int,
    max_age_s: int,
) -> bool:
    target_archive = root / ARCHIVE_NAME
    base_modules, base_blobs = try_read_target_byte_dump(target_archive)

    existing_last_used = read_last_used(root)
    new_last_used: dict[str, int] = {}

    archive_changed = False
    last_used_changed = False

    if delta_archive is not None and delta_archive.is_file():
        delta_modules, delta_blobs = read_byte_dump_file(delta_archive)
        for module, entries in delta_modules.items():
            base_mod = base_modules.setdefault(module, {})
            for key, recs in entries.items():
                base_recs = base_mod.setdefault(key, [])
                existing_pairs = {(v, fp) for v, fp, _ in base_recs}
                for ver_tok, fp_int, blob_hex in recs:
                    if (ver_tok, fp_int) in existing_pairs:
                        continue
                    base_recs.append((ver_tok, fp_int, blob_hex))
                    existing_pairs.add((ver_tok, fp_int))
                    if blob_hex not in base_blobs:
                        base_blobs[blob_hex] = delta_blobs[blob_hex]
                    sk = slot_key(module, key, ver_tok, f"{fp_int:032x}")
                    new_last_used[sk] = now_s
                    archive_changed = True
                    last_used_changed = True

    kept_modules: dict[str, dict[str, list[tuple[str, int, str]]]] = {}
    for module, entries in base_modules.items():
        for key, recs in entries.items():
            kept_recs: list[tuple[str, int, str]] = []
            for ver_tok, fp_int, blob_hex in recs:
                sk = slot_key(module, key, ver_tok, f"{fp_int:032x}")
                if sk in new_last_used:
                    kept_recs.append((ver_tok, fp_int, blob_hex))
                    continue
                if snapshot_slots is not None and sk not in snapshot_slots:
                    new_last_used[sk] = now_s
                    archive_changed = True
                    last_used_changed = True
                    kept_recs.append((ver_tok, fp_int, blob_hex))
                    continue
                prev_ts = existing_last_used.get(sk)
                if prev_ts is None:
                    new_last_used[sk] = now_s
                    last_used_changed = True
                    kept_recs.append((ver_tok, fp_int, blob_hex))
                    continue
                if sk in touched_slots:
                    new_last_used[sk] = now_s
                    if now_s - prev_ts >= refresh_after_s:
                        last_used_changed = True
                    kept_recs.append((ver_tok, fp_int, blob_hex))
                elif now_s - prev_ts > max_age_s:
                    archive_changed = True
                    last_used_changed = True
                else:
                    new_last_used[sk] = prev_ts
                    kept_recs.append((ver_tok, fp_int, blob_hex))
            if kept_recs:
                kept_modules.setdefault(module, {})[key] = kept_recs

    if set(existing_last_used) != set(new_last_used) or existing_last_used != new_last_used:
        if last_used_changed or (not (root / LAST_USED_NAME).is_file() and bool(new_last_used)):
            write_last_used(root, new_last_used)
            last_used_changed = True

    if archive_changed:
        root.mkdir(parents=True, exist_ok=True)
        tmp = root / f".{ARCHIVE_NAME}.{os.getpid()}.tmp"
        tmp.write_bytes(serialize_byte_dump(kept_modules, base_blobs))
        tmp.replace(target_archive)

    return archive_changed or last_used_changed


def merge_dir_files(
    target_dir: Path,
    delta_dir: Path,
    now_ns: int,
    ignore_names: set[str] | None = None,
) -> bool:
    if not delta_dir.is_dir():
        return False
    validate_tree_no_symlinks(delta_dir)
    ignore_names = ignore_names or set()
    changed = False
    for src in sorted(delta_dir.rglob("*")):
        if src.is_symlink():
            raise ValueError(f"refusing symlink in delta: {src}")
        if not src.is_file():
            continue
        rel = src.relative_to(delta_dir)
        if not is_safe_relative(rel):
            raise ValueError(f"unsafe relative path: {rel}")
        if is_ignored_cache_file(src.name, ignore_names):
            continue
        dst = target_dir / rel
        if dst.exists() or dst.is_symlink():
            continue
        ensure_no_symlink_components(target_dir, dst)
        dst.parent.mkdir(parents=True, exist_ok=True)
        tmp = dst.parent / f".{dst.name}.{os.getpid()}.tmp"
        shutil.copy2(src, tmp)
        os.utime(tmp, ns=(now_ns, now_ns))
        tmp.replace(dst)
        changed = True
    return changed


def prune_dir_files(
    target_dir: Path,
    now_ns: int,
    max_age_ns: int,
    ignore_names: set[str] | None = None,
) -> bool:
    if not target_dir.is_dir():
        return False
    ignore_names = ignore_names or set()
    removed = False
    for p in sorted(target_dir.rglob("*")):
        if p.is_symlink():
            continue
        if p.is_file():
            if is_ignored_cache_file(p.name, ignore_names):
                continue
            if now_ns - p.stat().st_mtime_ns > max_age_ns:
                p.unlink()
                remove_empty_parent_dirs(p, target_dir)
                removed = True
    return removed


def refresh_touched_files(
    target_dir: Path,
    rels: list[str],
    now_ns: int,
    refresh_after_ns: int,
    ignore_names: set[str] | None = None,
) -> bool:
    refreshed = False
    ignore_names = ignore_names or set()
    for rel_str in rels:
        rel = Path(rel_str)
        if not is_safe_relative(rel):
            raise ValueError(f"unsafe relative touched path: {rel_str}")
        if is_ignored_cache_file(rel.name, ignore_names):
            continue
        dst = target_dir / rel
        if not dst.is_file() or dst.is_symlink():
            continue
        ensure_no_symlink_components(target_dir, dst)
        prev_ns = dst.stat().st_mtime_ns
        os.utime(dst, ns=(now_ns, now_ns))
        if now_ns - prev_ns >= refresh_after_ns:
            refreshed = True
    return refreshed


def merge_ref_classes(
    target_dir: Path,
    delta_data: Path,
    touched_entries: list[str],
    now_ns: int,
    refresh_after_ns: int,
    max_age_ns: int,
) -> bool:
    changed = False
    target_dir.mkdir(parents=True, exist_ok=True)

    if delta_data.is_dir():
        for src_entry in sorted(delta_data.iterdir()):
            if src_entry.is_symlink() or not src_entry.is_dir():
                raise ValueError(f"unexpected item in ref-classes delta: {src_entry}")
            if not HEX32_RE.fullmatch(src_entry.name):
                raise ValueError(f"invalid ref-classes fingerprint dir: {src_entry.name}")
            markers = [m for m in MARKERS if (src_entry / m).is_file() and not (src_entry / m).is_symlink()]
            if len(markers) != 1:
                raise ValueError(f"ref-classes delta entry {src_entry.name} lacks unique marker")
            validate_tree_no_symlinks(src_entry)
            dst_entry = target_dir / src_entry.name
            if dst_entry.exists() or dst_entry.is_symlink():
                continue
            staging = target_dir / f".merge-{src_entry.name}-{os.getpid()}.tmp"
            if staging.exists() or staging.is_symlink():
                if staging.is_symlink():
                    staging.unlink()
                else:
                    shutil.rmtree(staging)
            try:
                shutil.copytree(src_entry, staging, symlinks=True)
                for item in staging.rglob("*"):
                    if item.is_symlink():
                        raise ValueError(f"refusing symlink in ref-classes delta: {item}")
                    if item.is_file() and item.name.startswith(".") and item.name.endswith(".tmp"):
                        item.unlink()
                os.utime(staging / markers[0], ns=(now_ns, now_ns))
                staging.replace(dst_entry)
            finally:
                if staging.is_symlink():
                    staging.unlink()
                elif staging.exists():
                    shutil.rmtree(staging)
            changed = True

    for entry_id in touched_entries:
        if not HEX32_RE.fullmatch(entry_id):
            raise ValueError(f"invalid touched ref-classes id: {entry_id}")
        entry = target_dir / entry_id
        if not entry.is_dir() or entry.is_symlink():
            continue
        for m in MARKERS:
            marker = entry / m
            if marker.is_file() and not marker.is_symlink():
                prev_ns = marker.stat().st_mtime_ns
                os.utime(marker, ns=(now_ns, now_ns))
                if now_ns - prev_ns >= refresh_after_ns:
                    changed = True
                break

    for child in sorted(target_dir.iterdir()):
        if not child.is_dir() or child.is_symlink():
            continue
        marker = None
        for m in MARKERS:
            cand = child / m
            if cand.is_file() and not cand.is_symlink():
                marker = cand
                break
        if marker is None or now_ns - marker.stat().st_mtime_ns > max_age_ns:
            shutil.rmtree(child)
            changed = True

    return changed


def read_delta_metadata(delta_root: Path) -> tuple[list[str], set[str]]:
    touched_entries: list[str] = []
    t_path = delta_root / "touched.json"
    if t_path.is_file():
        payload = json.loads(t_path.read_text(encoding="utf-8"))
        raw = payload.get("entries", [])
        if isinstance(raw, list):
            touched_entries = [str(x) for x in raw]

    touched_slots: set[str] = set()
    s_path = delta_root / "touched-slots.json"
    if s_path.is_file():
        payload = json.loads(s_path.read_text(encoding="utf-8"))
        raw = payload.get("slots", [])
        if isinstance(raw, list):
            for x in raw:
                parsed = parse_slot_key(str(x))
                if parsed is not None:
                    touched_slots.add(slot_key(*parsed))

    return touched_entries, touched_slots


def merge_unpacked_delta(target_dir: Path, delta_root: Path, args: argparse.Namespace) -> bool:
    now_s = current_now(args)
    now_ns = now_s * 1_000_000_000
    refresh_after_s = args.refresh_after_days * DAY_SECONDS
    refresh_after_ns = refresh_after_s * 1_000_000_000
    max_age_s = args.max_age_days * DAY_SECONDS
    max_age_ns = max_age_s * 1_000_000_000

    # Accept both new delta layout (<delta>/data + metadata) and direct data dir.
    delta_data = (
        delta_root / "data"
        if (delta_root / "data").is_dir()
        or (delta_root / "touched.json").is_file()
        or (delta_root / "touched-slots.json").is_file()
        or (delta_root / "prune.json").is_file()
        else delta_root
    )
    touched_entries, touched_slots = read_delta_metadata(delta_root)

    if args.kind == "byte-dump":
        delta_archive = (delta_data / ARCHIVE_NAME) if delta_data.is_dir() else None
        return sync_byte_dump_state(
            target_dir, delta_archive, touched_slots, None, now_s, refresh_after_s, max_age_s
        )
    if args.kind == "ref-classes":
        return merge_ref_classes(
            target_dir, delta_data, touched_entries, now_ns, refresh_after_ns, max_age_ns
        )
    if args.kind == "klib-references":
        klib_ignores = {ARCHIVE_NAME, LAST_USED_NAME}
        added_files = merge_dir_files(target_dir, delta_data, now_ns, ignore_names=klib_ignores)
        refreshed = refresh_touched_files(
            target_dir, touched_entries, now_ns, refresh_after_ns, ignore_names=klib_ignores
        )
        pruned_files = prune_dir_files(target_dir, now_ns, max_age_ns, ignore_names=klib_ignores)
        delta_archive = (delta_data / ARCHIVE_NAME) if delta_data.is_dir() else None
        dump_changed = sync_byte_dump_state(
            target_dir, delta_archive, touched_slots, None, now_s, refresh_after_s, max_age_s
        )
        return added_files or refreshed or pruned_files or dump_changed
    if args.kind == "dir-files":
        added_files = merge_dir_files(target_dir, delta_data, now_ns)
        refreshed = refresh_touched_files(target_dir, touched_entries, now_ns, refresh_after_ns)
        pruned_files = prune_dir_files(target_dir, now_ns, max_age_ns)
        return added_files or refreshed or pruned_files
    raise SystemExit(f"unsupported kind: {args.kind}")


def cmd_merge(args: argparse.Namespace) -> None:
    target_dir = Path(args.dir)
    delta_root = Path(args.delta)
    if not delta_root.is_dir():
        write_github_output(args.github_output, {"changed": "false"})
        return

    packed_delta = delta_root / DELTA_ARCHIVE_NAME
    if packed_delta.is_symlink():
        raise ValueError(f"refusing symlink delta archive: {packed_delta}")
    if packed_delta.is_file():
        with tempfile.TemporaryDirectory() as unpacked_str:
            unpacked = Path(unpacked_str)
            unpack_delta_archive(packed_delta, unpacked)
            changed = merge_unpacked_delta(target_dir, unpacked, args)
    else:
        changed = merge_unpacked_delta(target_dir, delta_root, args)

    write_github_output(args.github_output, {"changed": "true" if changed else "false"})


def cmd_prune(args: argparse.Namespace) -> None:
    target_dir = Path(args.dir)
    snapshot = json.loads(Path(args.snapshot).read_text(encoding="utf-8"))
    if snapshot.get("kind") != args.kind:
        raise SystemExit(f"snapshot kind mismatch: {snapshot.get('kind')} != {args.kind}")

    now_s = current_now(args)
    now_ns = now_s * 1_000_000_000
    refresh_after_s = args.refresh_after_days * DAY_SECONDS
    refresh_after_ns = refresh_after_s * 1_000_000_000
    max_age_s = args.max_age_days * DAY_SECONDS
    max_age_ns = max_age_s * 1_000_000_000

    touched_slots = read_touch_file(args.touch_file)
    changed = False

    if args.kind == "byte-dump":
        changed = sync_byte_dump_state(
            target_dir,
            None,
            touched_slots,
            set(snapshot.get("slots", [])),
            now_s,
            refresh_after_s,
            max_age_s,
        )
    elif args.kind == "ref-classes":
        snap_entries: dict[str, int] = dict(snapshot.get("entries", {}))
        seeded_ns: int | None = None
        if args.seeded_marker and Path(args.seeded_marker).exists():
            seeded_ns = Path(args.seeded_marker).stat().st_mtime_ns
        kept_count = 0
        if target_dir.is_dir():
            for child in sorted(target_dir.iterdir()):
                if not child.is_dir() or child.is_symlink():
                    continue
                marker = None
                for m in MARKERS:
                    cand = child / m
                    if cand.is_file() and not cand.is_symlink():
                        marker = cand
                        break
                if marker is None:
                    shutil.rmtree(child)
                    if child.name in snap_entries:
                        changed = True
                    continue
                mtime_ns = marker.stat().st_mtime_ns
                if seeded_ns is not None:
                    if mtime_ns <= seeded_ns:
                        shutil.rmtree(child)
                        changed = True
                        continue
                elif now_ns - mtime_ns > max_age_ns:
                    shutil.rmtree(child)
                    changed = True
                    continue
                kept_count += 1
                if child.name not in snap_entries:
                    changed = True
                elif mtime_ns > snap_entries[child.name] and (now_ns - snap_entries[child.name] >= refresh_after_ns):
                    changed = True
        if seeded_ns is not None and kept_count == 0:
            changed = False
    elif args.kind == "klib-references":
        snap_files: dict[str, int] = dict(snapshot.get("files", {}))
        pruned_files = prune_dir_files(target_dir, now_ns, max_age_ns, ignore_names={ARCHIVE_NAME, LAST_USED_NAME})
        curr_files = list_dir_mtimes(target_dir, ignore_names={ARCHIVE_NAME, LAST_USED_NAME})
        file_changed = pruned_files or any(rel not in snap_files for rel in curr_files) or any(
            curr_files[rel] > snap_files[rel] and (now_ns - snap_files[rel] >= refresh_after_ns)
            for rel in curr_files
            if rel in snap_files
        )
        dump_changed = sync_byte_dump_state(
            target_dir,
            None,
            touched_slots,
            set(snapshot.get("slots", [])),
            now_s,
            refresh_after_s,
            max_age_s,
        )
        changed = file_changed or dump_changed
    elif args.kind == "dir-files":
        snap_files = dict(snapshot.get("files", {}))
        pruned_files = prune_dir_files(target_dir, now_ns, max_age_ns)
        curr_files = list_dir_mtimes(target_dir)
        changed = pruned_files or any(rel not in snap_files for rel in curr_files) or any(
            curr_files[rel] > snap_files[rel] and (now_ns - snap_files[rel] >= refresh_after_ns)
            for rel in curr_files
            if rel in snap_files
        )
    else:
        raise SystemExit(f"unsupported kind: {args.kind}")

    write_github_output(args.github_output, {"changed": "true" if changed else "false"})


def classify_artifact_name(name: str) -> dict[str, str] | None:
    if not name.startswith(ARTIFACT_PREFIX):
        return None
    suffix = name[len(ARTIFACT_PREFIX) :]

    if suffix == "kotlin-toolchain-oracle":
        return {
            "artifact": name,
            "prefix": "kotlin-toolchain-oracle-",
            "path": "target/cache/kotlin-toolchain-oracle",
            "kind": "dir-files",
        }
    if suffix.startswith("recorded-kotlinc-bytes-conformance-"):
        ver = suffix[len("recorded-kotlinc-bytes-conformance-") :]
        if VERSION_RE.fullmatch(ver):
            return {
                "artifact": name,
                "prefix": f"{suffix}-",
                "path": "target/cache/class-dumps",
                "kind": "byte-dump",
            }
        return None
    if suffix.startswith("recorded-kotlinc-bytes-"):
        ver = suffix[len("recorded-kotlinc-bytes-") :]
        if VERSION_RE.fullmatch(ver):
            return {
                "artifact": name,
                "prefix": f"{suffix}-",
                "path": "target/cache/class-dumps",
                "kind": "byte-dump",
            }
        return None
    if suffix.startswith("recorded-kotlinc-native-bytes-"):
        ver = suffix[len("recorded-kotlinc-native-bytes-") :]
        if VERSION_RE.fullmatch(ver):
            return {
                "artifact": name,
                "prefix": f"{suffix}-",
                "path": "target/cache/native-recordings",
                "kind": "byte-dump",
            }
        return None
    m_ref = re.fullmatch(
        r"box-reference-classes-(?:(native|wasm-js|wasm-wasi)-)?([0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9._-]+)?)",
        suffix,
    )
    if m_ref:
        return {
            "artifact": name,
            "prefix": f"{suffix}-",
            "path": "target/cache/ref-classes",
            "kind": "ref-classes",
        }
    m_klib = re.fullmatch(
        r"box-klib-references-[0-9a-f]{64}-[A-Za-z0-9_]+-[A-Za-z0-9_]+-(native|wasm-js|wasm-wasi)-([0-9]+\.[0-9]+\.[0-9]+(?:-[A-Za-z0-9._-]+)?)",
        suffix,
    )
    if m_klib:
        return {
            "artifact": name,
            "prefix": f"{suffix}-",
            "path": "target/cache/klib-references",
            "kind": "klib-references",
        }
    return None


def cmd_classify_artifacts(args: argparse.Namespace) -> None:
    payload = json.loads(Path(args.input).read_text(encoding="utf-8"))
    if isinstance(payload, list):
        artifacts = [art for page in payload for art in page.get("artifacts", [])]
    else:
        artifacts = payload.get("artifacts", [])
    artifacts.sort(key=lambda art: int(art.get("id", 0)), reverse=True)
    entries: list[dict[str, object]] = []
    seen_prefixes: set[str] = set()
    for art in artifacts:
        if art.get("expired"):
            continue
        name = art.get("name", "")
        classified = classify_artifact_name(name)
        if classified is None:
            continue
        prefix = classified["prefix"]
        if prefix in seen_prefixes:
            continue
        seen_prefixes.add(prefix)
        entry: dict[str, object] = dict(classified)
        entry["artifact_id"] = str(art["id"])
        entries.append(entry)
    entries.sort(key=lambda e: str(e["artifact"]))
    write_github_output(
        args.github_output,
        {
            "has_deltas": "true" if entries else "false",
            "entries": json.dumps(entries, separators=(",", ":")),
        },
    )


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="cmd", required=True)
    kinds = ["byte-dump", "ref-classes", "klib-references", "dir-files"]

    p_snap = sub.add_parser("snapshot")
    p_snap.add_argument("--kind", required=True, choices=kinds)
    p_snap.add_argument("--dir", required=True)
    p_snap.add_argument("--out", required=True)
    p_snap.set_defaults(func=cmd_snapshot)

    p_ext = sub.add_parser("extract")
    p_ext.add_argument("--kind", required=True, choices=kinds)
    p_ext.add_argument("--dir", required=True)
    p_ext.add_argument("--snapshot", required=True)
    p_ext.add_argument("--out", required=True)
    p_ext.add_argument("--touch-file")
    p_ext.add_argument("--seeded-marker")
    p_ext.add_argument("--refresh-after-days", type=int, default=2)
    p_ext.add_argument("--max-age-days", type=int, default=7)
    p_ext.add_argument("--now", type=int)
    p_ext.add_argument("--github-output")
    p_ext.set_defaults(func=cmd_extract)

    p_merge = sub.add_parser("merge")
    p_merge.add_argument("--kind", required=True, choices=kinds)
    p_merge.add_argument("--dir", required=True)
    p_merge.add_argument("--delta", required=True)
    p_merge.add_argument("--refresh-after-days", type=int, default=2)
    p_merge.add_argument("--max-age-days", type=int, default=7)
    p_merge.add_argument("--now", type=int)
    p_merge.add_argument("--github-output")
    p_merge.set_defaults(func=cmd_merge)

    p_prune = sub.add_parser("prune")
    p_prune.add_argument("--kind", required=True, choices=kinds)
    p_prune.add_argument("--dir", required=True)
    p_prune.add_argument("--snapshot", required=True)
    p_prune.add_argument("--touch-file")
    p_prune.add_argument("--seeded-marker")
    p_prune.add_argument("--refresh-after-days", type=int, default=2)
    p_prune.add_argument("--max-age-days", type=int, default=7)
    p_prune.add_argument("--now", type=int)
    p_prune.add_argument("--github-output")
    p_prune.set_defaults(func=cmd_prune)

    p_cls = sub.add_parser("classify-artifacts")
    p_cls.add_argument("--input", required=True)
    p_cls.add_argument("--github-output")
    p_cls.set_defaults(func=cmd_classify_artifacts)

    args = parser.parse_args()
    args.func(args)


if __name__ == "__main__":
    main()

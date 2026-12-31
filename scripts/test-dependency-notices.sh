#!/usr/bin/env bash
# The license rule of scripts/dependency-notices.py: a release may link a crate only when one
# alternative of its license expression is permissive in every part.
set -euo pipefail
script="$(cd "$(dirname "$0")" && pwd)/dependency-notices.py"

permitted() {
  python3 "$script" --permits "$1" || { echo "expected '$1' to be permitted" >&2; exit 1; }
}
refused() {
  if python3 "$script" --permits "$1"; then echo "expected '$1' to be refused" >&2; exit 1; fi
}

permitted "MIT"
permitted "MIT OR Apache-2.0"
permitted "MIT/Apache-2.0"
permitted "Apache-2.0 WITH LLVM-exception"
permitted "(MIT OR Apache-2.0) AND Unicode-3.0"
permitted "MIT OR Apache-2.0 OR LGPL-2.1-or-later"
refused "GPL-3.0-only"
refused "LGPL-2.1-or-later"
refused "Apache-2.0 AND LGPL-3.0-or-later"
refused "GPL-3.0-only AND (MIT OR Apache-2.0)"
refused "(MIT OR Apache-2.0) AND GPL-3.0-only"
permitted "(MIT AND Unicode-3.0) OR GPL-3.0-only"
permitted "MIT AND (Apache-2.0 OR GPL-3.0-only)"
permitted "(Apache-2.0 WITH LLVM-exception OR GPL-3.0-only) AND MIT"
refused "MIT AND"
refused "(MIT"
refused "MPL-2.0"
refused "CDDL-1.0"
refused ""

# Which crates are listed, and where each one's license text comes from.
python3 - "$script" <<'PYTHON'
import importlib.util
import os
import sys
import tempfile

spec = importlib.util.spec_from_file_location("dependency_notices", sys.argv[1])
notices = importlib.util.module_from_spec(spec)
spec.loader.exec_module(notices)


def equal(actual, expected):
    if actual != expected:
        sys.exit(f"expected {expected!r}, got {actual!r}")


def write(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as file:
        file.write(text)


def refused(crate, supplied):
    try:
        texts = notices.license_texts(crate, supplied)
    except LookupError:
        return
    sys.exit(f"expected {crate} to be refused, got {texts!r}")


# A path dependency prints its path, spelled as the host spells it; the pair is read regardless.
equal(notices.tree_crates("member v0.1.0 (D:\\a\\krusty\\crates\\member)\n"
                          "member v0.1.0 (/home/a/krusty/crates/member)\n"
                          "registry-crate v1.2.3\nmacro-crate v2.0.0 (proc-macro)\n"),
      {("member", "0.1.0"), ("registry-crate", "1.2.3"), ("macro-crate", "2.0.0")})
equal(notices.is_third_party({"source": None}), False)
equal(notices.is_third_party({"source": "registry+https://github.com/rust-lang/crates.io-index"}), True)

with tempfile.TemporaryDirectory() as root:
    absent = os.path.join(root, "supplied", "absent")

    own = os.path.join(root, "own")
    write(os.path.join(own, "LICENSE-MIT"), "own text\n")
    write(os.path.join(own, "bundled", "LICENSE"), "bundled text\n")
    write(os.path.join(own, "src", "lib.rs"), "")
    equal(notices.license_texts(own, absent),
          [("LICENSE-MIT", "own text"), (os.path.join("bundled", "LICENSE"), "bundled text")])

    bare = os.path.join(root, "bare")
    write(os.path.join(bare, "src", "lib.rs"), "")
    refused(bare, absent)

    supplied = os.path.join(root, "supplied", "bare")
    write(os.path.join(supplied, "LICENSE"), "supplied text\n")
    equal(notices.license_texts(bare, supplied), [("LICENSE", "supplied text")])

    # A supplied text for a crate that carries its own is stale, and an empty folder supplies none.
    refused(own, supplied)
    os.makedirs(os.path.join(root, "supplied", "empty"))
    refused(bare, os.path.join(root, "supplied", "empty"))
PYTHON
echo "dependency-notices: ok"

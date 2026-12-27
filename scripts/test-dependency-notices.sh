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
echo "dependency-notices: ok"

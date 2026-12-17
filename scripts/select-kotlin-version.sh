#!/usr/bin/env bash
# Print the Kotlin reference version a run uses: KRUSTY_LANGUAGE_VERSION when it is an exact entry
# of the manifest (default: kotlin-versions), otherwise the newest stable entry. An override that is
# not an exact entry is an error that lists the supported versions; it is never aliased or stripped.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
manifest="${1:-$here/../kotlin-versions}"
requested="${KRUSTY_LANGUAGE_VERSION:-}"
if [ -z "$requested" ]; then
  exec "$here/max-kotlin-version.sh" "$manifest"
fi
supported="$(grep -vE '^\s*(#|$)' "$manifest" | awk '{print $1}')"
if printf '%s\n' "$supported" | grep -qxF -- "$requested"; then
  printf '%s\n' "$requested"
else
  echo "KRUSTY_LANGUAGE_VERSION=$requested is not a supported Kotlin version; supported: $(printf '%s' "$supported" | tr '\n' ' ')" >&2
  exit 2
fi

# Sourced by scripts/smoke.sh: what would otherwise fail a run many minutes in, checked first.
# Tested by scripts/test-smoke-preflight.sh.
source "$(dirname "${BASH_SOURCE[0]}")/require-jdk.sh"

# Completes a shallow clone: the release and attribution checks read history the clone lacks.
require_full_history() {
  [ "$(git rev-parse --is-shallow-repository)" = true ] || return 0
  echo "smoke: this clone is shallow; fetching the full history" >&2
  git fetch --quiet --unshallow origin || true
  [ "$(git rev-parse --is-shallow-repository)" = false ] && return 0
  echo "smoke: the clone is still shallow and the history checks need all of it;" >&2
  echo "smoke: run 'git fetch --unshallow origin' and start again" >&2
  exit 2
}

# The tools the steps run, Node.js only when a Wasm lane will use it, and the JDK.
require_smoke_tools() { # <lanes>
  local tool missing=()
  local tools=(cargo just jq git curl python3)
  [[ " $1 " != *" wasm-"* ]] || tools+=("${KRUSTY_NODE:-node}")
  for tool in "${tools[@]}"; do
    command -v "$tool" >/dev/null 2>&1 || missing+=("$tool")
  done
  if command -v cargo >/dev/null 2>&1; then
    cargo fmt --version >/dev/null 2>&1 || missing+=("rustfmt (rustup component add rustfmt)")
    cargo clippy --version >/dev/null 2>&1 || missing+=("clippy (rustup component add clippy)")
  fi
  if [ "${#missing[@]}" -gt 0 ]; then
    echo "smoke: install these before running smoke:" >&2
    printf 'smoke:   %s\n' "${missing[@]}" >&2
    exit 2
  fi
  require_jdk smoke || exit 2
}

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

# A toolchain that could not be provisioned stops the run here: the tests that need it would
# otherwise fail many minutes in, and read like failures of the change.
require_provisioned() { # <variable> <command...>
  local variable=$1 value
  shift
  if [ -z "${!variable:-}" ]; then
    if ! value="$("$@")" || [ -z "$value" ]; then
      echo "smoke: environment: could not provision $variable ('$*' failed, see above);" >&2
      echo "smoke: environment: restore the download and start again, or set $variable" >&2
      exit 2
    fi
    printf -v "$variable" '%s' "$value"
  fi
  export "${variable?}"
}

# The JDKs the tests look for (8, 11, 17, 21 and the box runner's 25), downloaded into
# target/cache/jdks when no installed home provides them. Reference classes are built for JVM
# target 25, so the tests that run them need it from the first test step on. Every download is
# checked before any export, so a failed one leaves nothing half set.
provision_smoke_jdks() {
  local homes name home
  if ! homes="$(scripts/provision-jdks.sh 8 11 17 21 25)"; then
    echo "smoke: environment: could not provision the JDKs the tests run on (see above)" >&2
    exit 2
  fi
  while IFS='=' read -r name home; do
    export "$name=$home"
  done <<<"$homes"
}

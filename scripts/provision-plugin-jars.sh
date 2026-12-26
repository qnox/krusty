#!/usr/bin/env bash
# Fetch every Maven jar the plugin corpora name, for one Kotlin version, into the dependency cache.
#
#   scripts/provision-plugin-jars.sh [kotlin-version]     default: `just max-version`
#
# A corpus descriptor (src/plugins/<name>/boxes/corpus.txt) names its reference plugin jar and its
# runtime jars (and `native-plugin-jar`, the build kotlinc-native loads) as artifacts: `maven:`, `google:` and `maven-kotlin:` ones come from a repository.
# The test process fetches a missing one lazily, but under a shared 60-second budget a slow
# transfer exhausts it and every later case fails with "needs the ... compiler plugin jar". This
# step fetches them once, with retries, before any test runs, and fails loudly when it cannot.
# A `klib-runtime = [<repository>:]<group>:<artifact>:<version>` line names the KLIB form of a runtime the Native
# and Wasm lanes link against; its `linuxx64`/`linuxarm64` (this host's Kotlin/Native target),
# `wasm-js` and `wasm-wasi` variants are fetched too; a `google:` runtime has no `wasm-wasi` variant,
# because Google's Maven repository publishes none. Maven Central answers 429 to a client that
# asks for several artifacts in a row, so a KLIB is retried with a growing wait.
# `KRUSTY_MAVEN_REPOSITORY` replaces Maven Central as the repository these downloads come from: CI
# sets it to its package cache, which Central's rate limit does not reach.
# Files land where `toolchain::ensure_maven` looks: `$KRUSTY_DEPS_CACHE/<artifact>-<version>.jar`,
# `$HOME/.cache/krusty-deps` when it is unset. Export the same value for this script and the tests.
set -euo pipefail
cd "$(dirname "$0")/.."

version="${1:-$(just max-version)}"
# The same default `toolchain::ensure_repository_artifact` reads, so a bare run primes what the tests use.
cache="${KRUSTY_DEPS_CACHE:-$HOME/.cache/krusty-deps}"
maven_central="${KRUSTY_MAVEN_REPOSITORY:-https://repo1.maven.org/maven2}"
dist_lib="$PWD/target/cache/kotlinc/$version/kotlinc/lib"
mkdir -p "$cache"

fetch() { # repository group artifact version
  local file="$cache/$3-$4.jar" url code
  [ -f "$file" ] && return 0
  url="$1/${2//.//}/$3/$4/$3-$4.jar"
  code=$(curl -sSL --retry 5 --retry-all-errors --retry-delay 2 --connect-timeout 10 --max-time 120 \
    -o "$file.download-$$" -w '%{http_code}' "$url" || echo "curl failed")
  if [ "$code" != 200 ]; then
    rm -f "$file.download-$$"
    echo "$url answered $code" >&2
    echo "cannot fetch $url" >&2
    return 1
  fi
  mv "$file.download-$$" "$file"
}

fetch_klib() { # repository group artifact version
  local file="$cache/$3-$4.klib" url wait code
  [ -f "$file" ] && return 0
  url="$1/${2//.//}/$3/$4/$3-$4.klib"
  for wait in 0 30 90 180; do
    sleep "$wait"
    code=$(curl -sSL --connect-timeout 10 --max-time 120 -o "$file.download-$$" -w '%{http_code}' "$url" || echo "curl failed")
    [ "$code" = 200 ] && { mv "$file.download-$$" "$file"; return 0; }
    echo "$url answered $code" >&2
    rm -f "$file.download-$$"
  done
  echo "cannot fetch $url" >&2
  return 1
}

case "$(uname -m)" in
  x86_64) native_suffix=linuxx64 ;;
  aarch64 | arm64) native_suffix=linuxarm64 ;;
  *) native_suffix="" ;;
esac

status=0
while IFS= read -r line; do
  key="${line%%=*}"; key="${key// /}"
  value="${line#*=}"
  if [ "$key" = klib-runtime ]; then
    repository="$maven_central"; suffixes="$native_suffix wasm-js wasm-wasi"
    IFS=: read -r first second third fourth <<<"${value// /}"
    case "$first" in
      google)
        repository=https://dl.google.com/android/maven2; suffixes="$native_suffix wasm-js"
        group="$second"; artifact="$third"; klib_version="$fourth" ;;
      maven) group="$second"; artifact="$third"; klib_version="$fourth" ;;
      *) group="$first"; artifact="$second"; klib_version="$third" ;;
    esac
    for suffix in $suffixes; do
      fetch_klib "$repository" "$group" "$artifact-$suffix" "$klib_version" || status=1
    done
    continue
  fi
  case "$key" in plugin-jar|native-plugin-jar|runtime) ;; *) continue ;; esac
  # `dist:<jar> | maven:<group>:<artifact>:<version>`: the distribution's jar wins when it ships it.
  dist=""
  IFS='|' read -ra alternatives <<<"$value"
  for alternative in "${alternatives[@]}"; do
    alternative="${alternative#"${alternative%%[![:space:]]*}"}"; alternative="${alternative%"${alternative##*[![:space:]]}"}"
    IFS=: read -r kind a b c <<<"$alternative"
    case "$kind" in
      dist) dist="$a"; [ -f "$dist_lib/$a" ] && break ;;
      maven) fetch "$maven_central" "$a" "$b" "$c" || status=1 ;;
      google) fetch https://dl.google.com/android/maven2 "$a" "$b" "$c" || status=1 ;;
      maven-kotlin) fetch "$maven_central" "$a" "$b" "$version" || status=1 ;;
    esac
  done
done < <(cat src/plugins/*/boxes/corpus.txt)
exit "$status"

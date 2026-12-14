#!/usr/bin/env bash
set -euo pipefail

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../.."
assets=site/public/demo-assets
bindings=target/browser-bindings
library_cache=target/browser-libraries
bindgen="${WASM_BINDGEN:-wasm-bindgen}"
if ! command -v "$bindgen" >/dev/null; then
    echo "Install the wasm-bindgen CLI as described in site/README.md." >&2
    exit 1
fi
mkdir -p "$assets" "$bindings"
maven=https://repo.maven.apache.org/maven2
google=https://dl.google.com/android/maven2

fetch() {
    local repository=$1 group=$2 artifact=$3 version=$4 name=$5
    local directory="$library_cache/${repository#https://}/$group/$artifact/$version"
    local archive="$directory/$artifact-$version.klib"
    if [[ ! -s "$archive" ]]; then
        mkdir -p "$directory"
        curl --fail --silent --show-error --location --retry 2 \
            "$repository/${group//./\/}/$artifact/$version/$artifact-$version.klib" \
            --output "$archive.tmp"
        mv -- "$archive.tmp" "$archive"
    fi
    cp -- "$archive" "$assets/$name.klib"
}

release=$(awk '$1 !~ /^#/ && NF { print $1 }' kotlin-versions |
    bash scripts/sort-kotlin-versions.sh | awk '!/-/ { stable = $0 } END { print stable }')
fetch "$maven" org.jetbrains.kotlin kotlin-stdlib-wasm-js "$release" kotlin-stdlib-wasm-js

# Use the same Compose runtime KLIBs as the project's Wasm conformance lane.
dependencies=()
while IFS=: read -r first second third fourth; do
    if [[ -z "$fourth" ]]; then
        repository=$maven group=$first artifact=$second version=$third
    else
        case "$first" in
            google) repository=$google ;;
            maven) repository=$maven ;;
            *) echo "Unsupported runtime repository $first" >&2; exit 1 ;;
        esac
        group=$second artifact=$third version=$fourth
    fi
    name="$artifact-wasm-js"
    fetch "$repository" "$group" "$name" "$version" "$name"
    dependencies+=("$name.klib")
done < <(awk '$1 == "klib-runtime" { print $3 }' src/plugins/compose/boxes/corpus.txt)

node --input-type=module -e '
    import { writeFileSync } from "node:fs";
    const [path, stdlib, ...dependencies] = process.argv.slice(1);
    writeFileSync(path, JSON.stringify({ stdlib, dependencies }) + "\n");
' "$assets/libraries.json" kotlin-stdlib-wasm-js.klib "${dependencies[@]}"

cargo build --locked -p krusty-browser --target wasm32-unknown-unknown \
    --profile browser --target-dir target
"$bindgen" --target web --no-typescript --out-name compiler \
    --remove-name-section --remove-producers-section --out-dir "$bindings" \
    target/wasm32-unknown-unknown/browser/krusty_browser.wasm

cp -- "$bindings/compiler.js" "$assets/compiler.js"
cp -- site/src/demo/archive-host.mjs "$assets/archive-host.mjs"
gzip -n -9 -c "$bindings/compiler_bg.wasm" > "$assets/compiler_bg.wasm.gz.tmp"
mv -- "$assets/compiler_bg.wasm.gz.tmp" "$assets/compiler_bg.wasm.gz"
wc -c "$bindings/compiler_bg.wasm" "$assets/compiler_bg.wasm.gz"

# Source Kotlin/Wasm external JavaScript functions

The source declares global external functions directly, and calls the JavaScript host with a scalar, a string, a renamed binding and plain Kotlin callbacks. The callback returning a string exercises conversion in both directions. `expected.stdout` records the exact output shared by the compiler test and the official Kotlin/Wasm comparison.

From this directory, set `distribution` to the official Kotlin 2.5.0 compiler distribution and run:

```sh
work=$(mktemp -d)
stdlib="$distribution/lib/kotlin-stdlib-wasm-js.klib"
"$distribution/bin/kotlinc-wasm" -Xwasm-target=wasm-js -nopack -ir-output-name oracle -ir-output-dir "$work/klib" -libraries "$stdlib" Main.kt
"$distribution/bin/kotlinc-wasm" -Xwasm-target=wasm-js -Xinclude="$work/klib" -Xir-produce-js -ir-output-name oracle -ir-output-dir "$work/program" -libraries "$stdlib"
node --import "$PWD/Host.mjs" "$work/program/oracle.mjs" > "$work/stdout" 2> "$work/stderr"
cmp expected.stdout "$work/stdout"
test ! -s "$work/stderr"
```

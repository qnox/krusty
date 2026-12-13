# A named iterator-loop binding from Kotlin/Wasm 2.0.0

This platform-specific fixture exercises the Kotlin/Wasm 2.0.0 serialized
iterator loop. The inner loop block opens with a `DEFINED` variable whose
initializer calls `next` without a call origin. The two loops use member and
extension operators. The consumer checks empty iteration, ordinary exhaustion,
and a loop that encounters both `continue` and `break`.

Regenerate in this directory with Kotlin 2.0.0 and its Wasm JS standard library.

```sh
kotlinc-js -Xwasm -Xwasm-target=wasm-js -Xir-produce-klib-file \
  -Xklib-relative-path-base="$PWD" -ir-output-name iteratorLoop \
  -ir-output-dir "$PWD" -libraries "$stdlib" "$PWD/Producer.kt"
```

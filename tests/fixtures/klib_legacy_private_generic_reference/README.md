# A generic reference to a file-private Kotlin/Wasm 2.0.0 function

The factory returns Kotlin's `KFunction2` reference to a private top-level
function as an ordinary function value. The archive records the same callable
and reflection target, two unbound values, and one type argument naming the
factory's own type parameter. The consumer invokes two applications and checks
both the preserved value and the new segment ID.

Regenerate in this directory with Kotlin 2.0.0 and its Wasm JS standard library.

```sh
kotlinc-js -Xwasm -Xwasm-target=wasm-js -Xir-produce-klib-file \
  -Xklib-relative-path-base="$PWD" -ir-output-name privateGenericReference \
  -ir-output-dir "$PWD" -libraries "$stdlib" "$PWD/Producer.kt"
```

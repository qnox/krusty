# Kotlin/Wasm 2.3.20 safe calls on non-null snapshots

Kotlin/Wasm JS 2.3.20 wrote `smartCastSafe.klib` from the `lib` module of
`tests/box_regressions/multimodule/dependencySafeCallOnNonNullSnapshot.kt`. Each safe call still
checks a compiler temporary against null, even though its initializer smart-casts the receiver
and the temporary is typed non-null. The selectors exercise a reference, a primitive and a
function value. The `main` module of the same program checks both receiver paths and that the
callback executes once.

With the matching `kotlin-stdlib-wasm-js-2.3.20.klib` in `$stdlib`, copy the `lib` module's file to
`Producer.kt` and regenerate the archive with the Kotlin 2.3.20 command-line distribution from the
directory that holds it:

```sh
kotlinc-js -Xwasm -Xwasm-target=wasm-js -Xir-produce-klib-file \
  -Xklib-relative-path-base="$PWD" -ir-output-dir "$PWD" -ir-output-name smartCastSafe \
  -libraries "$stdlib" "$PWD/Producer.kt"
```

# Secondary construction of a dependency value class

The producer and all consumer assertions live in
`tests/box_regressions/multimodule/dependencyValueClassSecondaryConstruction.kt`.
Kotlin/Wasm 2.0.0 produced this archive from the `lib` module after applying the
Wasm expansion of `OPTIONAL_JVM_INLINE_ANNOTATION`. The archive guard runs the
same `main` module's `box()` via an executable entry point.

To regenerate, write the prepared library module's `Lib.kt` to a scratch
directory. Set `stdlib` to the Kotlin/Wasm JS standard-library KLIB for Kotlin
2.0.0 and run from that directory.

```sh
kotlinc-js -Xwasm -Xwasm-target=wasm-js -Xir-produce-klib-file \
  -Xklib-relative-path-base="$PWD" -ir-output-name valueSecondary \
  -ir-output-dir "$PWD" -libraries "$stdlib" "$PWD/Lib.kt"
```

# A returned lambda captures a crossinline argument

Kotlin/Wasm 2.0.0 serializes the private inline function returning a lambda.
The returned lambda captures the crossinline argument supplied by its caller.
The consumer invokes two different returned values after the calls and checks
that each retained its own captured integer.

Regenerate with the producer's Kotlin/Wasm JS standard library.

```sh
kotlinc-js -Xwasm -Xwasm-target=wasm-js -Xir-produce-klib-file \
  -Xklib-relative-path-base="$PWD" -ir-output-name crossinlineClosure \
  -ir-output-dir "$PWD" -libraries "$stdlib" "$PWD/Producer.kt"
```

The producer and consumer sources live in
[the shared regression](../../box_regressions/multimodule/dependencyKlibClosureEscapingCrossinline.kt).
Use its `Producer.kt` section to regenerate this archive.

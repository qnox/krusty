# A negated membership from Kotlin/Wasm 2.0.0

This platform-specific archive serializes `!in` as a `Boolean.not` call with
origin `NOT_IN` on a `LongRange.contains` call with origin `IN`. The consumer
checks an interior element, both boundaries, both exterior cases, and an empty
range.

Regenerate in this directory with Kotlin 2.0.0 and its Wasm JS standard library.

```sh
kotlinc-js -Xwasm -Xwasm-target=wasm-js -Xir-produce-klib-file \
  -Xklib-relative-path-base="$PWD" -ir-output-name membership \
  -ir-output-dir "$PWD" -libraries "$stdlib" "$PWD/Producer.kt"
```

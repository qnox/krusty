# A nullable mutable loop receiver in a Kotlin/Wasm 2.0.0 archive

The loop tests a mutable local `N?` for non-null before reading its property
and repeating that read in the assignment's right operand. The serialized
receivers still carry the nullable type. The consumer checks an initially
null link, traversal to a live node, and traversal whose last link is null.

Regenerate in this directory with Kotlin 2.0.0 and its Wasm JS standard library.

```sh
kotlinc-js -Xwasm -Xwasm-target=wasm-js -Xir-produce-klib-file \
  -Xklib-relative-path-base="$PWD" -ir-output-name mutableLoopGuard \
  -ir-output-dir "$PWD" -libraries "$stdlib" "$PWD/Producer.kt"
```

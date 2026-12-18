# A constructor reference from Kotlin/Wasm 2.0.0

Kotlin/Wasm 2.0.0 serializes the `::Product` argument to `let` as a classic
`KFunction1<Int, Product>` reference. Its invocation and reflection symbols
identify the same constructor, and its sole argument slot remains unbound.
The consumer checks the null path and two distinct allocations.

Regenerate in this directory with Kotlin 2.0.0 and its Wasm JS standard library.

```sh
kotlinc-js -Xwasm -Xwasm-target=wasm-js -Xir-produce-klib-file \
  -Xklib-relative-path-base="$PWD" -ir-output-name constructorReference \
  -ir-output-dir "$PWD" -libraries "$stdlib" "$PWD/Producer.kt"
```

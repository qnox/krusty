# A lexical KLIB class overriding an inherited function

The producer and consumer are in the shared
`tests/box_regressions/multimodule/dependencyLexicalFunctionOverrideClosure.kt`.
Kotlin/Wasm 2.0.0 compiled its `lib` module's `Producer.kt`. Both compilers
link the archived producer in the Wasm comparison.

To regenerate, extract `Producer.kt` to a scratch directory, set `stdlib`
to Kotlin 2.0.0's Kotlin/Wasm JS standard-library KLIB, then use its compiler
from that directory.

```sh
kotlinc-js -Xwasm -Xwasm-target=wasm-js -Xir-produce-klib-file \
  -ir-output-dir "$PWD" -ir-output-name lexicalOverride \
  -libraries "$stdlib" "$PWD/Producer.kt"
```

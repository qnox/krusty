# Early returns in secondary dependency value constructors

The complete program lives in
`tests/box_regressions/multimodule/dependencyValueClassSecondaryEarlyReturns.kt`.
Kotlin/Wasm 2.0.0 produced this archive from the prepared library module.
The archive guard compares both compilers on the complete consumer and this same
dependency, checking direct and nonlocal early returns, a lambda-local return, and
ordinary fallthrough.

Write the prepared library module's `Lib.kt` to a scratch directory. Set `stdlib`
to the Kotlin/Wasm JS standard-library KLIB for Kotlin 2.0.0 and run from there:

```sh
kotlinc-js -Xwasm -Xwasm-target=wasm-js -Xir-produce-klib-file \
  -Xklib-relative-path-base="$PWD" -ir-output-name earlyReturn \
  -ir-output-dir "$PWD" -libraries "$stdlib" "$PWD/Lib.kt"
```

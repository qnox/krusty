# Kotlin/Wasm external JavaScript classes

`host.klib` is not committed: the tests build it from the sources here with the newest supported kotlinc-wasm (`krusty_test_support::fixture_klib`), with source paths relative to this directory. Its callers construct and call a class declared `private external class`, with an external constructor and external members, as the Compose runtime's `WeakReference` does.

From this directory, set `stdlib` to the Kotlin/Wasm JS standard library and run the reference compiler.

```sh
work=$(mktemp -d)
kotlinc-wasm -Xwasm-target=wasm-js -Xklib-relative-path-base="$PWD" -ir-output-name host -ir-output-dir "$work" -libraries "$stdlib" "$PWD/Producer.kt"
```

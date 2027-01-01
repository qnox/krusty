# Kotlin/Wasm external JavaScript functions

`host.klib` is not committed: the tests build it from the sources here with the newest supported kotlinc-wasm (`krusty_test_support::fixture_klib`), with source paths relative to this directory. Its callers call top-level `external fun` declarations, one of them under a `@JsName`, with scalar, `Boolean`, `String`, `Unit`, external-interface and function-typed operands. `Host.mjs` binds the global functions before the generated loader runs.

From this directory, set `stdlib` to the Kotlin/Wasm JS standard library and run the reference compiler.

```sh
work=$(mktemp -d)
kotlinc-wasm -Xwasm-target=wasm-js -Xklib-relative-path-base="$PWD" -ir-output-name host -ir-output-dir "$work" -libraries "$stdlib" "$PWD/Producer.kt"
kotlinc-wasm -Xwasm-target=wasm-js -nopack -ir-output-name main -ir-output-dir "$work/main" -libraries "$stdlib:$work/host.klib" Main.kt
kotlinc-wasm -Xwasm-target=wasm-js -Xinclude="$work/main" -Xir-produce-js -ir-output-name main -ir-output-dir "$work/app" -libraries "$stdlib:$work/host.klib"
node --import "$PWD/Host.mjs" "$work/app/main.mjs"
```

The program prints `OK`.

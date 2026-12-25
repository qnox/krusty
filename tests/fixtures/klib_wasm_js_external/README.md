# Kotlin/Wasm external JavaScript declarations

`host.klib` is not committed: the tests build it from the sources here with the newest supported kotlinc-wasm (`krusty_test_support::fixture_klib`), with source paths relative to this directory. The callers read top-level external properties and invoke methods on their external interface. One property shares a name with the loader’s instance exports. The narrow numeric results cross from a host method and property as JavaScript numbers. Another caller passes a Kotlin lambda to a file-private external function, and the host retains and invokes it twice after registration. `Host.mjs` supplies the host bindings before the generated loader runs.

From this directory, set `stdlib` to the Kotlin/Wasm JS standard library and run the reference compiler.

```sh
work=$(mktemp -d)
kotlinc-wasm -Xwasm-target=wasm-js -Xklib-relative-path-base="$PWD" -ir-output-name host -ir-output-dir "$work" -libraries "$stdlib" "$PWD/Producer.kt" "$PWD/Pulse.kt"
kotlinc-wasm -Xwasm-target=wasm-js -nopack -ir-output-name main -ir-output-dir "$work/main" -libraries "$stdlib:$work/host.klib" Main.kt
kotlinc-wasm -Xwasm-target=wasm-js -Xinclude="$work/main" -Xir-produce-js -ir-output-name main -ir-output-dir "$work/app" -libraries "$stdlib:$work/host.klib"
node --import "$PWD/Host.mjs" "$work/app/main.mjs"
```

The program prints `OK`.

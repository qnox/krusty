# A terminal inline statement in a suspend member

Kotlin/Wasm 2.0.0 produced `cpsStatementTail.klib` from `Producer.kt`. The
interface implementation ends with an inline call whose lambda suspends and
returns from the member after resumption. The consumer checks that execution
stops at the suspension and completes after resuming the stored continuation.

Set `stdlib` to the Kotlin/Wasm JS standard-library KLIB for Kotlin 2.0.0 and
run from this directory.

```sh
kotlinc-js -Xwasm -Xwasm-target=wasm-js -Xir-produce-klib-file \
  -Xklib-relative-path-base="$PWD" -ir-output-name cpsStatementTail \
  -ir-output-dir "$PWD" -libraries "$stdlib" "$PWD/Producer.kt"
```

The dependency harness links both compilers against the same archive and
compares their exact output.

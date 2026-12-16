# Data class copy defaults from Kotlin/Wasm 2.3.20

Kotlin/Wasm 2.3.20 serializes defaults for the data class's `copy` method as
reads of the original instance's private backing fields. The consumer checks
omissions in different parameter slots on two instances, and a call that
supplies every argument.

Regenerate in this directory with Kotlin 2.3.20 and its Wasm JS standard library.

```sh
kotlinc-js -Xwasm -Xwasm-target=wasm-js -Xir-produce-klib-file \
  -Xklib-relative-path-base="$PWD" -ir-output-name copyDefaults \
  -ir-output-dir "$PWD" -libraries "$stdlib" "$PWD/Producer.kt"
```

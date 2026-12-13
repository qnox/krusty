# An inherited inline member in a Kotlin/Wasm 2.0.0 archive

The private inline function passes a lambda that captures its ordinary inline
predicate to a final inline member of an open class. The call names the member
through its subclass. The consumer checks normal fallthrough and a non-local
return from the predicate.

Regenerate in this directory with Kotlin 2.0.0 and its Wasm JS standard library.

```sh
kotlinc-js -Xwasm -Xwasm-target=wasm-js -Xir-produce-klib-file \
  -Xklib-relative-path-base="$PWD" -ir-output-name inheritedInlineMember \
  -ir-output-dir "$PWD" -libraries "$stdlib" "$PWD/Producer.kt"
```

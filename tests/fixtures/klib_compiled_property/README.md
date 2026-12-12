# Kotlin/Wasm compiled property ABI

Kotlin/Wasm 2.5.0 with the Compose compiler plugin generated `compiledProperty.klib` from `Slots.kt`. Metadata exposes an annotated zero-argument function type. The producer's field, getter result, setter operand, and ordinary reader result carry the composer and change mask in the physical function type. The property, accessor, and ordinary reader identities remain those of their source declarations.

From this directory, set `libraries` to the Kotlin/Wasm JS stdlib and Compose runtime KLIBs joined with `:`, and set `compose_plugin` to the Kotlin compiler's Compose plugin JAR.

```sh
kotlinc-wasm -Xwasm-target=wasm-js -Xplugin="$compose_plugin" -Xklib-relative-path-base="$PWD" -ir-output-name compiledProperty -ir-output-dir "$PWD" -libraries "$libraries" "$PWD/Slots.kt"
```

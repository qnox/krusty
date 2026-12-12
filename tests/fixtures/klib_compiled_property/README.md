# Kotlin/Wasm compiled property ABI

Kotlin/Wasm 2.5.0 with the Compose compiler plugin generated `compiledProperty.klib` from `Slots.kt`. Metadata exposes an annotated zero-argument function type. The producer's field, getter result, setter operand, and ordinary reader result carry the composer and change mask in the physical function type. The property, getter, and ordinary reader retain their source identities. The setter is signed with its physical operand type.

From this directory, set `libraries` to the Kotlin/Wasm JS stdlib and Compose runtime KLIBs joined with `:`, and set `compose_plugin` to the Kotlin compiler's Compose plugin JAR.

```sh
kotlinc-wasm -Xwasm-target=wasm-js -Xplugin="$compose_plugin" -Xklib-relative-path-base="$PWD" -ir-output-name compiledProperty -ir-output-dir "$PWD" -libraries "$libraries" "$PWD/Slots.kt"
```

`Consumer.kt` reads and writes the property directly and through the producer's ordinary methods. It checks which callback was stored and invokes that callback in a real composition. With the Compose runtime's Wasm dependencies included in `libraries`, the Kotlin/Wasm reference program prints exactly `OK` followed by a newline.

```sh
work=$(mktemp -d)
consumer_libraries="$libraries:$PWD/compiledProperty.klib"
kotlinc-wasm -Xwasm-target=wasm-js -Xplugin="$compose_plugin" -nopack -ir-output-name consumer -ir-output-dir "$work/consumer" -libraries "$consumer_libraries" "$PWD/Consumer.kt"
kotlinc-wasm -Xwasm-target=wasm-js -Xinclude="$work/consumer" -Xir-produce-js -ir-output-name consumer -ir-output-dir "$work/program" -libraries "$consumer_libraries"
node "$work/program/consumer.mjs"
```

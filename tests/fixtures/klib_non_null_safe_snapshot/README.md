# Kotlin/Wasm 2.3.20 safe calls on non-null snapshots

Kotlin/Wasm JS 2.3.20 wrote `smartCastSafe.klib` from `Producer.kt`. Each safe call still
checks a compiler temporary against null, even though its initializer smart-casts the receiver
and the temporary is typed non-null. The selectors exercise a reference, a primitive and a
function value. `Consumer.kt` checks both receiver paths and that the callback executes once.

With the matching `kotlin-stdlib-wasm-js-2.3.20.klib` in `$stdlib`, regenerate the archive with
the Kotlin 2.3.20 command-line distribution from this directory:

```sh
kotlinc-js -Xwasm -Xwasm-target=wasm-js -Xir-produce-klib-file \
  -Xklib-relative-path-base="$PWD" -ir-output-dir "$PWD" -ir-output-name smartCastSafe \
  -libraries "$stdlib" "$PWD/Producer.kt"
```

The expected output from the Kotlin/Wasm reference runner is `OK` followed by a newline.

# A constructor captures an inherited member reference

Kotlin/Wasm 2.0.0 serializes the Kotlin reference `::increment` in
`Queue.callback` as a classic `KFunction0<Unit>` bound to the exact `Queue`
instance. Its signature names the member through `Queue`, while the linked
declaration is owned by `Counter`. The two callback values must keep their own
receivers. A reference captured directly in `Counter` also runs.

Regenerate in this directory with Kotlin 2.0.0 and its Wasm JS standard library.

```sh
kotlinc-js -Xwasm -Xwasm-target=wasm-js -Xir-produce-klib-file \
  -Xklib-relative-path-base="$PWD" -ir-output-name inheritedBound \
  -ir-output-dir "$PWD" -libraries "$stdlib" "$PWD/Producer.kt"
```

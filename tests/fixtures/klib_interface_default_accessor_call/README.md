# A delegated call of an inherited interface accessor

Kotlin generates a forwarding getter whose receiver has type `Derived<T>`. Its
serialized accessor signature names the member inherited from `Base<T>`. An
instance that inherits the default returns null. An instance that overrides the
property returns its stored value through the same call. A qualified `super`
access calls the same interface getter's body, which calls a helper.

Regenerate in this directory with Kotlin/Wasm 2.4.20 and its Wasm JS standard library.

```sh
kotlinc-wasm -Xwasm-target=wasm-js \
  -Xklib-relative-path-base="$PWD" -ir-output-name interfaceDefaultAccessor \
  -ir-output-dir "$PWD" -libraries "$stdlib" "$PWD/Producer.kt"
```

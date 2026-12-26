# An inherited inline member in a Kotlin/Wasm 2.0.0 archive

The private inline function passes a lambda that captures its ordinary inline
predicate to a final inline member of an open class. The call names the member
through its subclass. The consumer checks normal fallthrough and a non-local
return from the predicate.

The complete producer and all consumer assertions live in
`tests/box_regressions/multimodule/dependencyInheritedInlineMember.kt`. The
archive test executes the shared consumer against these same archived bytes
using both compilers.

To regenerate, write the `lib` module's `Producer.kt` to a scratch directory,
then run this command there with Kotlin 2.0.0 and its Wasm JS standard library.

```sh
kotlinc-js -Xwasm -Xwasm-target=wasm-js -Xir-produce-klib-file \
  -Xklib-relative-path-base="$PWD" -ir-output-name inheritedInlineMember \
  -ir-output-dir "$PWD" -libraries "$stdlib" "$PWD/Producer.kt"
```

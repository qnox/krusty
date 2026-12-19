# An inlined lambda captures a mutable variable through an object field

Kotlin/Wasm 2.0.0 produced `inlineSharedField.klib` from `Producer.kt` with
`-Xwasm -Xwasm-target=wasm-js -Xir-produce-klib-file -Xklib-relative-path-base=.`
and the matching Wasm JS stdlib. The archive comparator runs the shared consumer against those bytes.

The object's method passes the outer variable to an inline lambda through its
capture field. Both lambda invocations update the same variable in the caller.

The producer and consumer sources live in
[the shared regression](../../box_regressions/multimodule/dependencyKlibClosureSharedField.kt).
Use its `Producer.kt` section to regenerate this archive.

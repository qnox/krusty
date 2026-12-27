# A shared capture field survives suspension and resumption

Kotlin/Wasm 2.0.0 produced `suspendInlineSharedField.klib` from `Producer.kt`
with `-Xwasm -Xwasm-target=wasm-js -Xir-produce-klib-file -Xklib-relative-path-base=.`
and the matching Wasm JS stdlib. Wasm compares both compilers against those
bytes. Native produces a KLIB from the same source with its selected compiler.

An object method captures a mutable variable from its enclosing function and
invokes its inline lambda before and after a genuine suspension. The consumer
checks that the continuation parked before it resumes and that both writes
reached the original variable after completion.

The producer and consumer sources live in
[the shared regression](../../box_regressions/multimodule/dependencyKlibClosureSuspendSharedField.kt).
Use its `Producer.kt` section to regenerate this archive.

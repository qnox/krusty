# Native cinterop direct-call fixture

`direct_call.klib` is a packed metadata-only interop library generated with Kotlin/Native 2.4.20:

```text
cinterop -def direct_call.def -target linux_x64 -o direct_call
```

The fixture declares one scalar function and one pointer function used to pin a rejected boxed
carrier. Kotlin/Native's producer also writes `default/targets/linux_x64/native/cstubs.bc`; krusty
deliberately consumes only the archive manifest and `linkdata` metadata. The scalar implementation
is compiled independently by the regression, so the test covers the Native provider/backend
contract without adding cinterop generation, library discovery, or linker facts to the compiler.

# Platform library stand-in

`platform_standin.def` and `platform_standin.h` stand in for a Kotlin/Native platform library in
`tests/native_c_e2e/platform_posix.rs`. The regression builds Kotlin/Native's library from them
with the distribution's `cinterop` under the module name `org.jetbrains.kotlin.native.platform.posix`,
and krusty's replacement with `krusty cinterop` and `-DKRUSTY_PLATFORM_REPLACEMENT`, which hides the
one declaration only the stock library makes.

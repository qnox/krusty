# Native cinterop direct-call fixture

The tests build `direct_call` and `struct_fields` from their `.def` files with the provisioned
Kotlin/Native distribution's `cinterop` (`tests/native_c_e2e/interop.rs`), recorded under the shared
reference archive. No archive is committed. The command is:

```text
cinterop -def direct_call.def -compiler-option -I. -nopack -o direct_call
```

The fixture declares one scalar function and one pointer function whose `CValuesRef` parameter takes a
`CPointer` or `null` by address. Kotlin/Native's producer also writes `default/targets/linux_x64/native/cstubs.bc`; krusty
deliberately consumes only the archive manifest and `linkdata` metadata. The scalar implementation
is compiled independently by the regression, so the test covers the Native provider/backend
contract without adding cinterop generation, library discovery, or linker facts to the compiler.

`posix_pthread.def` is the `pthread.h` part of Kotlin/Native's own `platformDef/linux_x64/posix.def`,
with its package and compiler options. A regression builds it with `krusty cinterop` under the
platform library's unique name, `org.jetbrains.kotlin.native.platform.posix`, so that a library body
kotlinc-native compiled against the stock `platform.posix` binds its calls by exact signature to
krusty's direct-call declarations.

# Platform library stand-in

`platform_standin.def` and `platform_standin.h` stand in for a Kotlin/Native platform library in
`tests/native_c_e2e/platform_posix.rs`. The regression builds Kotlin/Native's library from them
with the distribution's `cinterop` under the module name `org.jetbrains.kotlin.native.platform.posix`,
and krusty's replacement with `krusty cinterop` and `-DKRUSTY_PLATFORM_REPLACEMENT`, which hides the
one declaration only the stock library makes.

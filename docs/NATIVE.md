# The Native backend: design

This is the design record for krusty's Native target: what it is built from, which decisions are
fixed, and how the parts still to come (C interop, more operating systems) fit them. Each module's
own doc comment covers its internals.

## The principle: Go-like

The Native backend follows Go's model: cross-platform from any host, with extremely fast
compilation, even at the expense of the generated code's runtime performance. When a choice
trades compile speed or simplicity against optimization depth, the fast and simple option wins
unless a measured workload shows the cost matters. For example, Cranelift is used rather than
LLVM, exceptions propagate through a checked slot rather than unwind tables, and C calls go
directly through the C ABI rather than through generated bridges.

## The property everything else serves: any target from any host

A user's build for any supported target, from any supported host, needs krusty and nothing else.
This means no C compiler, no system linker, no sysroot and no per-target toolchain download. This is
Go's defining build property, and krusty adopts it as a requirement rather than a feature. One
build step is outside it by the maintainer's decision (27 Dec 2026): making a cinterop library
from a `.def` file whose C code defines functions needs the build machine's C compiler. Compiling
and linking a Kotlin program never does, whatever libraries it uses. Each decision below is the one
that keeps the property:

- **krusty owns its runtime.** The runtime (allocator, collector, object model, strings, process
  entry) is freestanding C under `src/native/runtime/`, compiled once per target when krusty
  itself is built and carried inside the compiler (`src/native/prebuilt.rs`). It uses no C library:
  it talks to the kernel directly (`krusty_sys.h`), so building it needs only
  `clang --target=<triple>`, with no target libc or headers.
- **krusty owns its code generator, and emits no C.** Checked common IR is lowered to Cranelift IR
  (`src/native/codegen/`), and Cranelift writes a relocatable object.
- **krusty owns the final link** (`src/native/linker/`). Cross-compilation stops at the linker
  if the linker is the host's.

## Decided: Cranelift, as a library

Cranelift owns instruction selection and register allocation, and only those. Object layout, the
calling convention at every runtime boundary, collector integration, exception propagation and the
link stay krusty's. The lowering sits behind `native::codegen`'s boundary, so a hand-written
backend could replace Cranelift one architecture at a time. LLVM was not chosen: it would bring
back the per-target toolchain this design exists to avoid, and its build cost dominates a fast
compiler's.

## How an exception propagates

There is no unwinder. A `throw` stores the exception in one runtime slot and returns the frame's
zero value. Every call site loads that slot and branches, either to the innermost enclosing `try`'s
dispatch or out of the frame with the slot still set, which is the propagation.

- **Table-driven unwinding** needs Cranelift emitting `.eh_frame`, the linker placing it, and a
  DWARF CFI interpreter in the runtime. That is a phase, not an increment.
- **`setjmp`/`longjmp`** is rejected on correctness. It returns twice, which Cranelift's SSA cannot
  express, so a value kept in a register across the `try` would be silently stale.

The choice stays out of the IR: `IrExpr::Try`/`IrExpr::Throw` are unchanged, so moving to
unwind tables later touches only the lowering and the runtime.

For C interop this means a Kotlin function called *from* C, such as a `staticCFunction` callback,
must not let an exception reach C. C code does not check the slot. Like Kotlin/Native, a callback
that throws terminates the program.

## Embedding thread lifetimes

A foreign host brackets each call into Kotlin with `kt_callback_enter`/`kt_callback_leave`.
Those callbacks retain their existing temporary attachment behavior. A host that needs persistent
per-thread object slots additionally calls `kt_thread_lifetime_begin` at OS-thread routine entry
and its matching `kt_thread_lifetime_end` after the final callback, immediately before that routine
exits. The registration is non-nestable and belongs to that same OS thread. Main and threads started
by `kt_thread_start` already have managed lifetimes and need no host registration.

`kt_thread_object_slot` is available only while that registered or managed thread holds the mutator
lock in Kotlin. Its declaration token identifies one exact declaration; each thread gets a stable,
initially null reference slot. The slot remains a GC root between callbacks, while expired callback
stacks do not. Ending the lifetime removes those roots and frees the slots. This is an explicit
embedding contract: it does not detect exits of unregistered foreign threads, emit module TLS, or
by itself implement Kotlin `@ThreadLocal` object lowering.

## Runtime state and threads

Today one lock, held by a thread while it runs Kotlin or the runtime (`krusty_threads.c`), makes
every runtime global safe: at most one thread mutates the heap, and every other thread is parked at
a recorded point. The aim is Kotlin code running on several cores. That cannot be one change, so the
runtime is made ready first, and what new runtime code does must not make that harder.

A thread can also leave the lock behind and keep running: an unlocked window (`kt_window_open`,
`kt_window_poll`, `kt_window_close`). In a window a thread allocates from the chunks it leases
(`kt_gc_allocate_in_window`) and polls; it never blocks or calls foreign code, and a thread that needs
either closes the window first. A collection holds the lock, so no thread can open a window during
it, sets a stop flag and sleeps until every open window has parked at its next poll (or closed). Only a
poll or a close parks a thread, and neither lies inside an allocation, so every object is complete
when the world is stopped; the parked thread's stack pointer is recorded and its callee-saved registers
spilled, which makes its roots those of a thread in a foreign call. Nothing in generated code opens a
window yet: `tests/native_runtime/unlocked_windows.c` drives it from C threads, since Kotlin code cannot
run unlocked until the runtime entries it reaches are safe without the lock (`entries.tsv`).

`crates/krusty-native/runtime/state.tsv` lists every mutable global the runtime defines, read from the
compiled objects (a test fails on a global without a row and on a row without a global). The tag says
how the global is kept consistent:

- `lock`: written by threads that run Kotlin, safe only because of the mutator lock. Each one needs
  its own answer (per-thread, atomic, or a narrower lock) before threads run in parallel.
- `thread`: belongs to the running thread, such as the exception in flight.
- `world-stopped`: touched only by the collecting thread while every other thread is stopped.
- `init-once`: written before a second thread exists, constant afterwards.
- `atomic`: accessed with C11 atomics, the memory order stated where it is used.

A thread that calls foreign code does not unlock the mutator lock: it marks the lock as held by a
thread that is away. A thread that waits for the lock takes it from an away holder with one
compare-and-swap, and the holder takes it back on return if nobody did. A waiter also looks for the
lock for a few microseconds before it sleeps, and the holder wakes no sleeper while one looks. Without
this every short foreign call (a socket read or write) sleeps and wakes a thread across cores.

A thread inside an initializer that publishes state before it has built it (a singleton, a file's
properties, a class's statics, enum entries) does not yield the lock at a poll. A foreign call in it
does release the lock, since the call may wait for another thread. A thread that reads that state
while the initializer's thread is away waits for the initializer to end, as in Kotlin/Native, where
only the threads that touch the same declaration wait; the thread inside it reads its own half-built
state. A read of built state pays one load of `kt_blocked_inits`.

Rules for new runtime code:

1. A new mutable global gets a row in `state.tsv` with the tag that is true now; prefer `thread`,
   `init-once` or `atomic` over `lock`.
2. State of one thread lives in that thread's record, not in a new global.
3. A read of a collection never writes its storage. A reader loads the storage pointer once, takes
   the length from the storage itself and checks the index against that, so a program's data race
   gives a wrong answer and never an access outside the array.
4. A lazily computed value kept in an object is a pure function of immutable data, published with one
   aligned word. A structure of several words is built completely and published through one pointer.
5. A loop over data a program can change reads its bound once. A loop that can run for long is written
   so a safepoint check can be added at its back edge.
6. A word-sized reference store into the heap from runtime C is a plain aligned store, not a
   multi-step update.
7. Nothing waits for a lock while holding a reference the collector must see: wait only where the
   thread has recorded its registers and stack.
8. Do not rely on "only one thread runs" except through a global tagged `lock`.

### Runtime entries that touch shared state

`crates/krusty-native/runtime/entries.tsv` lists, for every function the runtime exports, how it
reaches state tagged `lock` or `world-stopped`, directly or through the functions it calls:
`yields` when it can hand the mutator lock to another thread (it reaches `kt_mutator_lock`) or
reaches shared state and also calls back into compiled code, as a comparator, `equals`, `toString`
or a `forEach` lambda does, and that code polls for safepoints; `locked` when it reads or writes
shared state and does neither; and `allocates` when the only shared state it reaches is the
allocator (`kt_gc_allocate`), which a program running its threads in parallel
(`-Xnative-parallel`) protects on its own. Boxing, string and collection operations, and every path
that raises an exception, are `allocates`: the boxed-value caches are filled once at start, and the
exception in flight lives in the thread's own block, so neither needs a lock. Such a program takes
a runtime lock around a `locked` entry and releases it around a callback or a hand-over. The list
is derived from the compiled objects and `state.tsv`, and a test fails for a function that is
missing from it or listed with the wrong kind, so a new runtime function cannot be forgotten. Calls
back are found by disassembling the x86-64 objects (`objdump`) for calls through a pointer; a
`switch` jump table looks the same, so the list errs towards `yields`.

## The linker

The linker reads 64-bit little-endian ELF relocatables (`SHT_RELA` only) and writes an `ET_EXEC`
image at the fixed base `0x400000`, in two `PT_LOAD` segments aligned to the architecture's largest
page. The runtime is built non-PIC with a small code model, so the handful of relocation kinds each
psABI defines for that model is all it applies. It is deliberately much less than a general
linker; each limit below is a decision, not an omission.

- **Fixed base, two segments.** The image is linked at `0x400000`: one read+execute `PT_LOAD`
  (ELF header, program headers, every `.text`, then every read-only data section) and one
  read+write `PT_LOAD` (every `.data`, then `.bss` as memory past the file), starting on the next
  multiple of the architecture's maximum page size (`Arch::max_page_size` in
  `src/native/target_contract.rs`: 4 KiB on x86_64 and riscv64, 64 KiB on AArch64) in the file and
  in memory, so file offset and address stay congruent and no kernel page size puts both segments
  in one page. Both segments are aligned to that size. No PIC, and no section headers unless
  `KRUSTY_NATIVE_SYMBOL_TABLE` is set: that appends a `.symtab` of every function and data symbol
  at its final address, after the loaded segments, together with `.text`, `.data` and `.bss`
  sections that describe them. A symbol belongs to the section containing its address and is
  absolute (`SHN_ABS`) only when no loaded segment contains it. So `gdb`/`nm` can name a crashing
  program's functions without moving anything that loads. The whole image must fit the 4 GiB the
  small code models address.
- **Imports from shared libraries** (`src/native/linker/{dynamic,libraries}.rs`; design below in
  "Importing from shared libraries"). A program that references functions it
  does not define, which an `ImportLibrary` exports, is linked dynamically. The output adds
  `PT_PHDR`, `PT_INTERP`, `PT_DYNAMIC` and `PT_GNU_STACK`, and gets one bind-now offset-table slot
  plus one stub per import. Each import is bound at its library's default symbol version. It stays
  non-PIE at the fixed base, so references to an import resolve at link time to its stub. Only
  libraries something is imported from are `DT_NEEDED`; with no imports the image is the static
  one, byte for byte. Variables in shared libraries (copy relocations) are refused. Tests:
  `dynamic.rs` links a call for every target from in-memory `ImportLibrary`s and checks the
  headers, dynamic entries, versions, relocation and stub. `mod.rs` links a program against the
  host's own zlib and C library and runs it.
- **Read-only data shares the executable segment.** A separate read-only segment is cheap to add
  when the runtime holds something worth protecting; until then `.rodata` is readable and
  executable.
- **No relaxation.** Every instruction stays where the assembler put it. RISC-V `RELAX`/`ALIGN` are
  accepted as no-ops (the runtime is built with `-mno-relax`), and section alignment is honoured up
  to the maximum page size; a larger or non-power-of-two alignment is an error (and `build.rs`
  refuses a runtime object that asks for one, so the target is reported unavailable at build time).
- **RISC-V ABI is checked, and `e_flags` merged** (`src/native/linker/abi.rs`). Every input must
  say `lp64d` (`EF_RISCV_FLOAT_ABI_DOUBLE`) with `EF_RISCV_RVE`, `EF_RISCV_RV64ILP32` and every
  reserved or vendor bit clear; `.riscv.attributes` must say a 16-byte stack and an `rv64i…` ISA,
  and no two inputs may state conflicting privileged-spec versions, A6C/A7 atomic ABIs, or `x3`/`gp`
  uses. Undefined unaligned-access/atomic-ABI values and unrecognized mandatory attributes are
  errors rather than neutral facts. The output is `lp64d` plus the union of the inputs'
  `EF_RISCV_RVC` and `EF_RISCV_TSO` (0x5 against the runtime). x86_64 and AArch64 define no flags
  and use 0.
- **Relocations** implemented: x86_64 `64`, `PC32`, `PLT32` (PC-relative to S: no PLT), `32`, `32S`;
  AArch64 `ABS64`, `PREL32`, `ADR_PREL_PG_HI21`, `ADD_ABS_LO12_NC`, `LDST{8,16,32,64,128}_ABS_LO12_NC`
  (a target not aligned to the access size is refused, as `ld.lld` does), `CALL26`, `JUMP26`;
  RISC-V `64`, `32`, `BRANCH`, `JAL`, `CALL`/`CALL_PLT`, `PCREL_HI20` + `PCREL_LO12_I/S` (paired by
  the `auipc` address), `HI20`, `LO12_I/S`, `RVC_BRANCH`, `RVC_JUMP`. Every field is range-checked;
  a `hi20` is checked as `value + 0x800`, the quantity that has to fit.
- **Symbols.** Globals resolve by name — a strong definition over any weak one, for every
  reference including the weak definer's own; an undefined weak reference is 0; two strong
  definitions are an error. `SHN_ABS` symbols resolve to their value; symbols in empty sections are
  placed. Thread-local storage and `SHN_COMMON` symbols are reported as unsupported (the runtime is
  built `-fno-common` and has no TLS), and so is any other loadable section kind it does not place
  (notes and `.eh_frame` are dropped: nothing reads them).
- **`SHT_RELA` only.** An object with an `SHT_REL` or `SHT_CREL` table is refused
  (`UnsupportedRelocationTable`): their addends are implicit in the patched bytes or encoded, and
  reading `REL` as `RELA` would take every addend as 0. The x86_64, AArch64 and RISC-V psABIs
  specify `RELA`, and nothing krusty links emits anything else.
- **Inputs are checked, never trusted.** Every object must be a 64-bit little-endian `ET_REL` for
  the target's `e_machine`, else a `ForeignObject`/`Parse` error; a relocation or symbol offset
  outside its section, or a relocation in `.bss`, is a `Parse` error — never a panic or a write into
  a neighbouring section.
- `runtime_symbols(target)` lists what the prebuilt runtime defines, for the code generator to keep
  Kotlin names clear of it.
- Tests: `src/native/linker/{elf,relocate,abi}.rs` link objects built in Rust (`object`'s ELF
  writer, a dev-dependency, with each object's real `e_flags`) and assert the exact program headers
  per architecture, the patched bytes of every relocation kind on each architecture (expected
  encodings cross-checked with `llvm-mc`), the merged RISC-V `e_flags`, and each error above; no C
  toolchain needed. `src/native/linker/mod.rs` links against the real prebuilt runtime for every
  target in `NativeTarget::ALL` and runs the result for every target the host can run: its own
  natively, any other under a `qemu-<arch>` user-mode emulator found on `PATH` (a host without one
  links but does not run those). A build without the runtime skips them, except under `CI`.

### Interface calls: decided at the link

A call through a member of a module interface goes to the member's stub, `kt_itf_<module>_<n>`,
which no object defines. Every object records, for each type it emits that has instances, which
function stands at each number of the type's interface table (section
`.kt_interface_implementations.<module>`, read by the link and not loaded). A record holds the
member number rather than a reference to the stub: an implementation's own signature can differ
from the member's (a value-class property implementing a generic one), and the stubs that exist
are exactly the ones calls use. Only the link sees every type
of the program, so it decides each member there, in the spirit of the JVM's devirtualization of
interfaces with one or two implementations, but ahead of time and without deoptimization:

- one function implements the member: the stub symbol is bound to that function, so every call is
  a direct call;
- two functions implement it, and one of them is reached from a single type: the stub compares the
  receiver's type with that type and jumps directly to either function;
- otherwise: the stub reads `receiver.type.itable[i]` and jumps through it.

A stub never makes a frame: it jumps, so the implementation returns straight to the caller. The
records are what makes this sound, so every type descriptor with instances writes them; a
descriptor that is only ever a supertype (an interface, an abstract or sealed class) writes none.

A member number means something only in the module that numbered it. Each module therefore also
names, per number, the KLIB declaration identity of every interface function standing there
(section `.kt_interface_identities.<module>`), and a class of a dependent module that implements a
dependency's interface records its implementation by that identity
(`.kt_interface_dependency_implementations`), its own override or the dependency's exported
default. The link joins the two, so a dependency's stub sees every implementation in the program.
A property's getter and setter are named by the property's own KLIB signature and the accessor's
role, so an implementation overriding the property and one inheriting the dependency's exported
accessor default are recorded the same way.

An object the runtime makes records nothing, so no stub reaches it. Where a class the runtime makes
implements the interface declaring a dependency member (the runtime's `StringBuilder` implements
`Appendable`, which the stdlib's `joinTo` appends through), the call site hands an instance of it
to the runtime function realizing the class's own member. A call site that dispatches among the
classes of its file implementing the member tests those first, then each such runtime class, and
only a receiver of none of them reaches the abstract-method failure. A call site that calls the stub
tests each such runtime class first and hands every other receiver to the stub. A member such a
class implements with no runtime function declines; the builder's `Appendable` members all have
one, its range `append` included.

The interface tables are the link's as well. Only a member whose stub looks a table up needs an
entry, so the link numbers just those members, program-wide, each at the lowest index that no
other such member holds in a table of a type implementing it, builds each type's table from the
records, and points the type's `KType.itable` at it; the code generator leaves the field empty.
Two members no type implements both share an index, so a table is as short as the members its
type actually reaches through a table lookup.

### Importing from shared libraries: Go's split

Which programs depend on a C library at run time follows Go and its cgo mode:

- **No C library linked:** the program is static and uses no libc, like a Go binary built without
  cgo. `platform.posix` and `platform.linux` calls (sockets, `epoll`, files, clocks) are served by
  the runtime's own system-call layer, as Go's `syscall` package is. Threads are the runtime's own,
  started with `clone` on a stack the runtime maps.
- **A C library linked** (SQLite, zlib, anything a cinterop library names): that library needs
  libc itself, so the program imports libc and the library dynamically, as a Go program built with
  cgo does. Its threads must then start through `pthread_create`, so that libc has per-thread
  state for C code on every thread. The runtime's thread-start entry is the one switch between the
  two modes.
- **Loading a library at run time** (`dlopen`, `dlsym`, `dlclose`) is a call only a dynamic loader
  can serve, so a program that reaches one is dynamic too. The trigger is reachability, as for
  every C library call: the target's C library facts carry `libc.so.6`, `libpthread.so.0` and
  `libdl.so.2` (glibc 2.19, the oldest the target supports, keeps `dlopen` and `dlsym` in the last
  two; newer releases keep them as stubs of the same symbols), and the link imports a name from
  them only when nothing else defines it. A program that never calls them stays static, and
  `-ldl` alone changes nothing. The library it loads is the program's own business: it is
  found by the loader at run time.
- **macOS and Windows** have no stable system-call ABI, so programs there always import
  `libSystem` or `kernel32` dynamically, as Go programs do.

Either way the link is krusty's own and needs no toolchain. Imports are linked as follows:

- **Static unless something is imported.** A program that imports nothing is the same static image
  as before. Its runtime never needs a C library.
- **The image stays non-PIE at the fixed base.** Nothing in the program or runtime is relocated at
  load time. Each imported function gets one offset-table slot, which the loader fills, and one
  stub in the executable segment that jumps through it. Any reference to the import resolves at
  link time to its stub, exactly as a reference to a defined function would. So the code generator
  and runtime need no PIC or GOT handling.
- **Bind now.** `DF_BIND_NOW`: every slot is bound before the program starts, so there is no
  lazy-binding trampoline, and a missing function fails at startup, not at its first call.
- **At the default version.** Each import records the version its library makes default
  (`name@@VERSION`) in `.gnu.version_r`. An unversioned reference would bind to the oldest
  definition, which for some C library functions (`pthread_cond_wait`, `realpath`) is a
  compatibility shim.
- **Functions only.** A variable exported by a shared library would need a copy relocation. Its
  import is refused by name.
- **The executable exports nothing.** Its hash table is empty, so its runtime's own names
  (`memcpy`, `kt_*`) never interpose on a library's.
- **The interpreter** is the target C library's dynamic loader at its psABI path
  (`NativeTarget::dynamic_loader`).

**What works today, and what is refused.** The linker side of the split is in place. The
runtime side is not yet:

- The runtime's thread start is not yet switched to `pthread_create`.
- Until it is, the linker refuses a program that imports from a shared library and can reach
  the runtime's thread-start entry (`kt_thread_start`) from its entry point, because such a
  thread would have no C library state. The runtime is linked whole, so being defined does not
  count. The runtime is compiled with one section per function, and reachability follows
  relocations section by section.
- The switch lands together with a regression that calls C from a spawned Kotlin thread.

The runtime's `_start` still runs the program. With a dynamic image, the loader has already
initialized the C library by the time `_start` is entered, so C library calls from Kotlin work.
Nothing yet runs the C library's `atexit` handlers or flushes its `stdio` buffers at exit. That
arrives with the cgo-mode runtime entry and thread start.

### What a link needs from a library: captured once, not read at every build

The linker takes each library as an `ImportLibrary`: the name the loader finds it by, and the
functions it exports with their default versions. It never reads a library file itself.

- **The facts are captured once**, when a cinterop library is made against the target's headers
  and libraries, and travel inside that klib. A program built later needs only its klibs, for any
  target from any host.
- **Reading an ELF shared object** (`ImportLibrary::from_elf_shared_object`) is one way to capture
  them, and the one used for the host. The loader name is the library's `DT_SONAME`. A library
  without one must be given the name it is linked as, since only the caller knows it.
- **Names are exact.** A library name, symbol name or version that is not UTF-8, is empty, or
  contains NUL is refused rather than normalized, because the loader matches each one byte for
  byte.
- **For the C library of each target,** krusty ships the captured facts the same way it ships the
  prebuilt runtime, so a cgo-mode program needs no target sysroot either. This is the arrangement
  Zig uses to cross-link against glibc.

## C interop

The goal is compatibility with Kotlin/Native's cinterop at the source level. Code written against
`kotlinx.cinterop`, `platform.posix`, `platform.zlib` or a `.def`-generated library compiles
unchanged.

- **Direct calls, never bridges.** Kotlin/Native's platform klibs reach C through LLVM-bitcode
  stubs (`@CCall(id = "knifunptr_…")` plus `cstubs.bc`). krusty links no LLVM: it reads that
  bitcode itself (`crates/krusty-native/src/bitcode`) and translates the helpers a program
  reaches into Cranelift functions. The translator handles helpers that only call and return
  pointers, integers and floats; any other helper is an error that names it and the instruction,
  and so is one whose parameters or result carry an attribute that changes the C calling
  convention (`byval`, `sret`, `inreg`, `signext`, `zeroext`, …), never a translation that passes
  the value plainly. A program links a published library's stubs the same way: a declaration
  annotated `@CCall(id = …)` references the id as a symbol, and when the program leaves that symbol
  undefined the link looks it up among the globals of each interop library's `cstubs.bc`,
  translates the helper the global points at and defines the symbol with it. Only helpers the
  program reaches are translated, so an unused helper the translator would refuse is harmless; a
  reached one it refuses fails the link with its name. Kotlin/Native's *direct* call mode
  (`cinterop -Xccall-mode direct`, the `both` default for user libraries) puts everything a direct
  call needs into the metadata:
  - `@CCall.Direct(name = "deflate")` on each function
  - `@CStruct.MemberAt(offset)` on struct fields
  - `@CStruct.VarType(size, align)` on struct companions
  - `const val`s for constant macros

  The code generator calls the named C symbol with the target's C calling convention, through
  Cranelift. krusty consumes that format and nothing else.
- **krusty makes its own cinterop libraries.** It reads a `.def` file, preprocesses and parses the
  C headers itself, computes each struct's layout for the target's ABI, and writes a klib in that
  direct-call format, with the library's link facts (`ImportLibrary`) beside the metadata.
  Kotlin/Native's `cinterop -Xccall-mode direct` is used only as the reference its output is
  compared with, in tests. The platform libraries (`platform.posix`, `platform.linux`,
  `platform.zlib`) are made the same way from Kotlin/Native's own `.def` files.
- **What direct mode cannot express**, Kotlin/Native's direct mode cannot either: a macro that
  expands to an expression rather than a constant. `errno` is the important case: it is
  `(*__errno_location())`. It is declared, with a `@CCall.Direct` name that says why it cannot be
  called.
- **A function the `.def` file itself defines** (the code after `---`) is compiled when the library
  is made, by the build machine's C compiler (`KRUSTY_CINTEROP_CC`, else `clang`, `cc` or `gcc` on
  the path), into an object under the library's `included/` directory. Its functions are exported
  under a name that carries the library's, so two libraries that each define a `static` helper of
  one name link into one program. Only the sysroot's headers are searched, never the host's. Only
  `clang` is told the target, so a library for another target than the host's needs `clang`; any
  other compiler is refused for it by name rather than shipping a host object. A build that finds no
  compiler fails and says to install one. `-Xskip-def-code` leaves the code out instead: the
  functions stay declared but not callable, and the build needs no compiler and cannot depend on
  one. The platform libraries are made that way, so what they contain does not depend on the build
  machine. A program that links a library takes an `included/*.a` member only when it defines a
  symbol the program still needs, as a linker takes an archive member.
- **The library is metadata only** (`src/native/cinterop/library/`), laid out as
  `cinterop -Xccall-mode direct` lays one out: manifest, module header and package fragments, with
  no IR and no bitcode. A dependency KLIB's body that calls one of its C functions links to that
  function's metadata declaration by exact signature, as to one a library serializes, and the call
  is the same direct call a source call is. So does a struct member accessor: a class reaching
  `kotlinx.cinterop.NativePointed` is carried as the address of the C struct it stands for, never
  laid out, and an accessor the provider authenticated by its `@CStruct.MemberAt(offset)` loads or
  stores the member's carrier at that address plus the offset (a struct-typed member is the
  address itself). Array and bit-field members are not realized yet. The library's declarations are those of the `.def`
  file's own headers (all of them, or those its `headerFilter` names) and of its code, plus every
  struct, enum and typedef they reference. The library depends only on the standard library, so a
  referenced type from another header (`size_t`, `__va_list_tag`) is declared in it too, as
  Kotlin/Native declares it with `-no-default-libs`. Types from the platform libraries are not yet
  imported from them.
- **Per-target ABI, never the host's.** Struct layout, integer widths (`long` is 64-bit on LP64
  Linux and macOS, 32-bit on LLP64 Windows) and how a struct is passed by value are computed for
  the target: SysV x86-64, AAPCS64 (and Apple's variant), RISC-V LP64D, and Win64.
- **Headers are read in three stages** under `src/native/cinterop/`: the preprocessor (clang's
  predefined macros and krusty's own freestanding headers per target), the declaration parser
  (`declarations/`), and the layout engine (`layout.rs`). The parser builds an index-based model
  (`model.rs`) of the typedefs, functions, records, enums and globals a header set declares,
  including the GNU extensions glibc uses (`__attribute__`, `__asm__` labels, `__extension__`,
  `__mode__`, `__typeof__`). A `static inline` function's body is skipped and the function is
  recorded as defined, because Kotlin/Native does not bind those by default. A constant
  expression can measure a type (`sizeof`, `_Alignof`, `__builtin_offsetof`), so parsing is done
  per target. Layout follows clang's algorithm: SysV bitfield placement, `packed` and
  `aligned(n)`, and AAPCS64's rule that an unnamed bitfield counts toward a struct's alignment.
  Against clang for the posix, linux, zlib and sqlite3 header sets on Kotlin/Native's x86_64
  glibc 2.19 sysroot, every record's size, alignment and field offsets (bitfields included) and
  every typedef's size match. `#pragma pack(n)`, `push`/`pop` (including named frames), reset, and
  `_Pragma("pack(…)")` carry their maximum member alignment into each record definition.
- **Making a library: `krusty cinterop`.** It takes Kotlin/Native's `cinterop` options (`-def`,
  `-header`, `-pkg`, `-o`, `-target`, `-compiler-option(s)`, `-linker-option(s)`, `-nopack`,
  `-no-default-libs`, `-Xmodule-name`, `-Xccall-mode direct`) and refuses the rest by name. In
  particular, `-Xccall-mode both` is refused because the library has no indirect-call bridges.
  It writes a packed `.klib` named after `-o` (a directory with `-nopack`), whose package is
  `-pkg`, else the `.def` file's `package`, else the `.def` file's name, as Kotlin/Native chooses
  it. Headers are read below the target's own sysroot, never the build machine's `/`. The sysroot
  is the glibc archive that Kotlin/Native builds the target against, pinned by URL and SHA-256 in
  `src/native_sysroots.tsv`, downloaded into krusty's dependency cache on first use
  (`KRUSTY_NATIVE_SYSROOT_MIRROR` names another base URL for the same file). krusty reads no
  Kotlin/Native distribution or `~/.konan` to find it. The manifest's `includedHeaders` name
  sysroot headers relative to it (`usr/include/…`), as Kotlin/Native's do, and the compiler's own
  headers (`stddef.h`, `stdarg.h`, `limits.h`, `stdint.h`, `inttypes.h`, `stdatomic.h`) by SHA-256.
  Those are the clang resource headers of the LLVM bundled with Kotlin/Native, carried byte for
  byte (Apache-2.0 with LLVM exception, notices kept in each file) so the hashes equal
  Kotlin/Native's. They match upstream LLVM 21 except `stddef.h`, which has a musl branch upstream
  lacks, so refresh them from the Kotlin/Native distribution, not from upstream.
- **Link facts travel with the library.** The `-l`/`-L` options of `linkerOpts` (and of
  `-linker-option`) are resolved when the library is made: each `lib<name>.so` is found in the
  `-L` directories, then the target's multiarch and common library directories, and read into an
  `ImportLibrary`. A `lib<name>.so` that is a GNU ld script is read as ld reads it: the inputs its
  `GROUP`, `INPUT` and `AS_NEEDED` lists name are found in turn, an absolute path below the
  sysroot and a `-l` like any other. A static archive among them is refused, as is any other
  script command. The facts are written to `default/targets/<target>/imports` as text: a
  `library <soname>` line, then `function <name> [<version>]` or `data <name> [<version>]` per
  export. Any other linker option is refused. So the libraries are read on the machine that
  makes the interop library, and a program built against it later needs only the klib.
- **The target's C library is not captured.** A `-l` naming one of its libraries
  (`NativeTarget::c_library_names`: glibc's `c`, `m`, `pthread`, `rt`, `resolv` and the rest) is
  the program's C library, not a C library the interop library adds. Kotlin/Native's `posix.def`
  names only those (`-lresolv -lm -lpthread -lutil -lcrypt -lrt`), so a program against
  `platform.posix` links no C library and stays static: the runtime serves its calls, as Go's
  split has it. A program in cgo mode takes the C library's facts from those krusty ships for the
  target, never from an interop library.
- **A program links the libraries its interop klibs name.** `native::NativeKlibInputs` opens the
  program's typed KLIB inputs once and derives both the ordinary semantic provider and the Native
  import list from that one frozen archive generation. The `imports` entry is part of the snapshot
  fingerprint, so replacing an unpacked KLIB cannot pair declarations from one generation with
  link facts from another. Facts from each `interop=true` KLIB are read for the program's target,
  in KLIB order, and the program is linked with them (`link_program_with_libraries`). A KLIB that
  is not an interop library names no C library, and one without an `imports` entry for the target
  names none either. An interop KLIB made for another target, and facts that are not lines `encode`
  writes, are refused by name: the facts are authoritative, and the shared object is never read at
  program link time. Its declarations reach the frontend through the ordinary KLIB provider,
  which authenticates each `@CCall.Direct`.
- **krusty's platform libraries stand in for the stock ones** (`native::PlatformLibraries`). A
  program that names Kotlin/Native's `platform.posix` reads krusty's direct-mode build of it
  instead, chosen where the Native KLIB inputs are assembled (`NativeKlibInputs::open_with_platform`):
  an `interop=true` input whose `unique_name` krusty has a build of is read from that build, in the
  same role. The two are the same library only if their manifests agree on the module, the
  release and format versions, the target, `depends`, and every `.def` property that decides
  which declarations exist and how they link (`package`, `headers`, `headerFilter`,
  `compilerOpts`, `linkerOpts`, `excludedFunctions`, `excludedMacros`), compared word by word on
  the manifest of the archive actually opened. Any other difference is refused, naming the field
  and both values; the producer's own record (`includedHeaders`, forward declarations,
  `ir_provider`, `short_name`) is not compared. An input krusty has no build of is read as given.
- **Declarations only the stock library makes are named, never bridged.** krusty's build records
  in `default/stock_only_signatures` the `IdSignature`s Kotlin/Native's library declares and its
  own does not, one per line as `klib dump-metadata-signatures` prints them. A library body that
  calls one is declined as a call of a declaration Kotlin/Native's library declares and krusty's
  does not, rather than as an unknown callee.
- **The platform libraries are made from sources, never checked in.** For each release and target
  krusty makes them, `scripts/platform-libraries.sh` builds them with `krusty cinterop` from the
  Kotlin/Native distribution's `.def` files: a first build, the stock-only signatures as `comm -23`
  of the two libraries' signature dumps, then the packed build that records them. In a checkout
  `just platform-libraries <release>` writes `target/cache/platform-libraries/<release>/<target>/`,
  which tests and the compiler find there; CI makes them before every job that compiles Native
  programs. A release archive carries the directory as `platform-libraries/` beside the executable,
  so a user's build needs no Kotlin/Native distribution. `KRUSTY_PLATFORM_LIBRARIES` names another
  directory of the same layout. A release and target krusty makes libraries for, with no such
  directory to be found, is an error naming where it looked, never the stock library instead.
  The directory records beside the libraries what made them (`<release>/.generator`, a digest of
  `src/cinterop` and the script, which `krusty cinterop -Xgenerator-identity` prints); a krusty with
  another digest refuses them and says to run `just platform-libraries <release>` again, since
  libraries kept from an older krusty can lack what a link needs now.

## The compiler command

`krusty kotlinc-native` is the user's entry to the Native backend. It takes Kotlin/Native's
`kotlinc-native` options (`-library`/`-l`, `-produce program`, `-output`/`-o`, `-target`,
`-module-name`, `-no-default-libs`) and refuses the rest by name. It compiles the sources against
the Kotlin/Native distribution's stdlib KLIB and the `-library` KLIBs (`NativeKlibInputs`), with
`Entry::Main`, and links a static `.kexe` with krusty's linker and the shared libraries the
interop KLIBs' link facts name. Diagnostics are rendered as the JVM driver renders them, and no
program is written when there is an error.

`-produce library` is refused for now: krusty's KLIB writer serializes declarations and the inline
templates it supports, not ordinary function bodies, so a program could not link a library krusty
wrote. Until it does, a first-party library's sources are compiled into the program in the same
invocation, and third-party KLIBs (with their kotlinc-written IR) are passed with `-library`.

## Other operating systems

Linux (ELF) is the only operating system today. macOS and Windows reuse everything above the
object format:

- **macOS:** a Mach-O writer with `LC_LOAD_DYLIB` and bind info for imports, ad-hoc code signing
  (required on arm64), and a runtime entry and syscall layer through `libSystem` (macOS has no
  stable raw-syscall ABI, so the runtime links `libSystem` there). Library facts come from the
  SDK's text `.tbd` stubs, so no Mac is needed to build for one.
- **Windows:** a PE/COFF writer whose import directory names DLLs (`ucrtbase.dll`,
  `kernel32.dll`, `ws2_32.dll`) directly from the captured facts, so no `.lib` import libraries
  are needed. The runtime's system layer goes through `kernel32`, and Win64 is the calling
  convention.

Each is an import writer and a runtime system layer behind the same `ImportLibrary` and
`NativeTarget` boundary, not a change to cinterop, the frontend or the code generator.

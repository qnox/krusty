//! The runtime every native program links against: freestanding C under `runtime/`, compiled once
//! per target when krusty itself is built (`build.rs`) and carried inside the compiler (the
//! prebuilt table the linker draws on). Its two public headers are read here only by the test
//! below, which compiles a C program against nothing but the runtime's own declarations for
//! every supported target; that is a syntax check, not a link.
//!
//! **It is freestanding: it does not use a C library.** That is not minimalism for its own sake —
//! it is what makes cross-compilation a property rather than a feature. Go's defining build
//! property is that `GOOS=linux GOARCH=arm64 go build` works on any machine with nothing installed,
//! because nothing in a Go binary needs a target C toolchain. A runtime that called `printf` would
//! need a target libc, its headers and a target linker for every architecture — the per-target
//! toolchain problem Go exists to avoid. Talking to the kernel directly removes it:
//! `clang --target=<triple>` compiles any registered architecture with no sysroot at krusty's build
//! time, and krusty's own linker joins the result with a program's objects, so one host produces
//! binaries for all of them and a user's build touches no C toolchain at all.
//!
//! Only the compiler-provided freestanding headers are used (`stdint.h`, `stddef.h`, `stdbool.h`),
//! which C11 §4 guarantees exist without a hosted implementation.
//!
//! The runtime is sixteen translation units over four headers:
//!
//! * `SYS_HEADER` (`krusty_sys.h`) is the kernel interface — the syscall shim per architecture
//!   and the page-mapping primitives over it. It is the whole of the target-specific surface, a
//!   header of `static inline` functions so every file reaches the kernel the same way.
//! * `HEADER` (`krusty_rt.h`) is the contract generated code is written against.
//! * `krusty_internal.h` is what the runtime's own translation units share and generated code
//!   never sees: the layout of a built-in value and the helpers one file defines for another. It
//!   is not exposed here, because nothing outside the runtime may include it.
//! * `krusty_rt.c` is the object model, strings and string builders, boxing, class literals,
//!   `lazy`, pairs and ranges.
//! * `krusty_string_search.c` is the stdlib's native `String` searches, by UTF-16 unit.
//! * `krusty_string_builder_insert.c` is `StringBuilder.insert`, built from the builder's own cut and
//!   append.
//! * `krusty_unsigned_arrays.c` is unsigned array value-class identity and its retained signed
//!   storage, equality, content hashing and rendering.
//! * `krusty_collections.c` is lists, and how any `Iterable` is walked; `krusty_maps.c` is maps
//!   and sets, and the companions and `Unit` the runtime keeps as static objects.
//! * `krusty_classes.c` is identity, equality and hashing of any value, what `is` and a cast ask,
//!   and the stdlib functions that throw.
//! * `krusty_lang.c` is `kotlin.*`'s arithmetic and unsigned integers, `Throwable` and the
//!   exception in flight, `kotlin.test`'s assertions, callable references, string literals and
//!   the console.
//! * `krusty_appendable.c` is `Appendable`'s range `append` on the runtime's string builder, which
//!   reads the value it cuts through the builder's and the strings' own entry points.
//! * `krusty_fp.c` renders a floating-point value as Kotlin does — the shortest decimal that reads
//!   back as the same value — and computes the floating remainder.
//! * `krusty_gc.c` is the heap: allocator and a mark-sweep collector with conservative roots and a
//!   precisely traced heap. It knows nothing about any particular type; every object tells it,
//!   through its `KType` descriptor, which of its fields are references.
//! * `krusty_threads.c` is the mutator lock, the registry of threads that run Kotlin, and the
//!   threads the runtime starts itself with `clone`; one that foreign code started attaches when
//!   it calls into Kotlin.
//!   A thread holds the lock while it runs Kotlin and releases it in foreign code, recording its
//!   registers and stack pointer, which is what the collector scans it by.
//! * `krusty_start.c` is the process boundary: `_start`, which with no C library the runtime must
//!   supply itself, the arguments and environment the kernel leaves on the initial stack, and
//!   standard input's lines. Text from outside is decoded from UTF-8 here, ill-formed bytes and all,
//!   so every `String` the rest of the runtime walks is well-formed.
//!
//! * `krusty_posix.h` and the `krusty_posix_*.c` units are the POSIX a static program calls in
//!   place of a C library, served from system calls with glibc's names, errno and struct layouts:
//!   files (`_io`), sockets and epoll (`_net`), the process, signals and clocks (`_process`),
//!   threads, mutexes and the per-thread `errno` behind the thread pointer (`_thread`), and
//!   `<string.h>` (`_string`). The rest of the runtime never calls them; it reaches the layer only
//!   through two weak hooks a thread runs at its start and end, so a program that links a real C
//!   library can leave the layer out.
//!
//! Every value the runtime allocates, it allocates through the collector.
//!
//! **The descriptor is also the class.** `KType` names its superclass and carries the vtable, so
//! `is` walks the `super` chain and a method call is `obj->type->vtable[slot]` — the header stays
//! one word and the collector's contract stays `header->type`.
//!
//! `tests/native_runtime_e2e.rs` builds C drivers together with every runtime source using the
//! host's clang, and runs them on the host.

use krusty::kotlin_version::{KotlinVersion, Quirk, ReferenceProfile};

/// The bits passed to `kt_runtime_library_quirks`, as numbered in `krusty_rt.h`.
pub fn library_quirks(profile: ReferenceProfile) -> i64 {
    let optional = [
        (Quirk::StringCompareToAnswersOnlyTheSign, 1),
        (Quirk::StringBuilderReversedRangeIsIllegalArgument, 2),
        (Quirk::FunctionReferenceEqualityAsksItsReceiver, 4),
    ];
    let ranges = i64::from(profile.at_least(KotlinVersion::V2_5_0)) * 8;
    optional
        .into_iter()
        .filter(|(quirk, _)| profile.has(*quirk))
        .fold(ranges, |bits, (_, bit)| bits | bit)
}

/// The kernel interface, shared by every translation unit of the runtime.
///
/// One syscall shim per supported architecture. Everything above it is portable C, which is why
/// adding an architecture is a matter of adding a register convention and four numbers rather
/// than porting a runtime.
#[cfg(test)]
const SYS_HEADER: &str = include_str!("../runtime/krusty_sys.h");

/// The header a C program that links against the runtime includes.
#[cfg(test)]
const HEADER: &str = include_str!("../runtime/krusty_rt.h");

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    /// The two public headers are complete on their own: a C program that includes nothing but
    /// them compiles for every target the runtime supports, so generated code or a driver needs
    /// no file of the runtime's private ones.
    #[test]
    fn the_exposed_headers_compile_for_every_target() {
        // The compiler the build script built the embedded runtime with (`KRUSTY_RUNTIME_CC`, else
        // clang), so an override is what is tested rather than whatever clang is on `PATH`. If
        // it built the runtime, it can be run now; only a build with no runtime at all has none,
        // and that is a pass nowhere but outside CI, as for the prebuilt table.
        let compiler = env!("KRUSTY_RUNTIME_COMPILER");
        if !crate::prebuilt_available() {
            assert!(
                std::env::var_os("CI").is_none(),
                "CI must compile the runtime headers, but krusty was built without `{compiler}`"
            );
            return;
        }
        let directory = std::env::temp_dir().join(format!(
            "krusty-runtime-headers-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&directory).expect("create a scratch directory");
        std::fs::write(directory.join("krusty_sys.h"), SYS_HEADER).expect("write krusty_sys.h");
        std::fs::write(directory.join("krusty_rt.h"), HEADER).expect("write krusty_rt.h");
        let program = directory.join("program.c");
        std::fs::write(
            &program,
            "#include \"krusty_rt.h\"\n#include \"krusty_sys.h\"\n\
             void kt_program_entry(void) { kt_sys_write(1, \"OK\\n\", 3); }\n",
        )
        .expect("write the program");
        // Every supported target, from the one list the build script and the target model read:
        // a target added there is compiled here too.
        for triple in crate::NativeTarget::ALL
            .iter()
            .map(|target| target.triple())
        {
            let output = Command::new(compiler)
                .arg(format!("--target={triple}"))
                .args([
                    "-std=c11",
                    "-ffreestanding",
                    "-nostdlib",
                    "-fsyntax-only",
                    "-Wall",
                    "-Werror",
                ])
                .arg("-I")
                .arg(&directory)
                .arg(&program)
                .output()
                .expect("run the runtime compiler");
            assert!(
                output.status.success(),
                "{triple}: a program including only the exposed headers must compile:\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        let _ = std::fs::remove_dir_all(&directory);
    }
}

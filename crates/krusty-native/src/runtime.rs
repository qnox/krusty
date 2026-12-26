//! The runtime every native program links against: freestanding C under `runtime/`, compiled once
//! per target when krusty itself is built (`build.rs`) and carried inside the compiler (the
//! prebuilt table the linker draws on). The tests compile C against the runtime headers
//! and verify the platform-specific imports needed by the macOS and Windows process boundaries.
//!
//! The shipped Linux runtime is freestanding and can link without a C library. Go's defining build
//! property is that `GOOS=linux GOARCH=arm64 go build` works on any machine with nothing installed,
//! because nothing in a Go binary needs a target C toolchain. A runtime that called `printf` would
//! need a target libc, its headers and a target linker for every architecture — the per-target
//! toolchain problem Go exists to avoid. Talking to the kernel directly removes it:
//! `clang --target=<triple>` compiles any registered architecture with no sysroot at krusty's build
//! time, and krusty's own linker joins the result with a program's objects, so one host produces
//! binaries for all of them and a user's build touches no C toolchain at all.
//!
//! Only compiler-provided freestanding headers are used (`stdint.h`, `stddef.h`, `stdbool.h`).
//! The macOS and Windows console and page-memory shims declare their platform imports directly,
//! so their objects also compile without a target SDK.
//!
//! The runtime is sixteen translation units over four headers:
//!
//! * `SYS_HEADER` (`krusty_sys.h`) supplies console and page-memory operations to runtime
//!   translation units. Linux uses native syscalls. The macOS and Windows shims use system
//!   imports through `krusty_darwin_sys.h` and `krusty_windows_sys.h`.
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
//! * `krusty_type_reflection.c` reads the compiler’s static `KType` objects.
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
//! * `krusty_workers.c` is the part of `kotlin.native.concurrent.Worker` that parks and wakes a
//!   thread (`current`, `park`, `executeAfter`, `processQueue`) and the `ExternalRCRef` handles its
//!   jobs travel in, which is what kotlinx.coroutines' `runBlocking` waits on.
//! * `krusty_platform.c` answers the `Konan_Platform_*` entries `kotlin.native.Platform` reads the
//!   target's facts through: processors, endianness, operating system and architecture.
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

/// The text of `krusty_rt.h`, which marks the helpers that never leave an exception pending.
const HEADER: &str = include_str!("../runtime/krusty_rt.h");

/// Whether the runtime helper `symbol` is declared `KT_NEVER_THROWS` in `krusty_rt.h`: it records no
/// exception through `kt_throw`, and nothing it calls does. Generated code skips the
/// pending-exception check after a call to one. The marker sits next to the declaration, where
/// whoever edits the helper sees it; this reads it, so the compiler keeps no list of its own.
pub(crate) fn never_throws(symbol: &str) -> bool {
    static NEVER_THROWS: std::sync::OnceLock<std::collections::HashSet<&'static str>> =
        std::sync::OnceLock::new();
    NEVER_THROWS
        .get_or_init(|| marked_helpers(HEADER))
        .contains(symbol)
}

/// The allocation function for an object of `size` bytes: the smallest size class that holds it,
/// as `kt_gc_allocate_<bytes>`, or `None` for an object larger than every class, which
/// `kt_gc_allocate` takes. The classes are the ones the header declares.
pub(crate) fn allocation_function(size: u32) -> Option<&'static str> {
    static CLASSES: std::sync::OnceLock<Vec<(u32, &'static str)>> = std::sync::OnceLock::new();
    let classes = CLASSES.get_or_init(|| allocation_classes(HEADER));
    // A request is at least the header, which the smallest class holds.
    classes
        .iter()
        .find(|(bytes, _)| *bytes >= size)
        .map(|&(_, symbol)| symbol)
}

/// The `kt_gc_allocate_<bytes>` functions a header declares, smallest first.
fn allocation_classes(header: &str) -> Vec<(u32, &str)> {
    let mut classes: Vec<(u32, &str)> = marked_helpers(header)
        .into_iter()
        .filter_map(|symbol| {
            let bytes = symbol.strip_prefix("kt_gc_allocate_")?.parse().ok()?;
            Some((bytes, symbol))
        })
        .collect();
    classes.sort_unstable();
    classes
}

/// The names declared on a line that starts with `KT_NEVER_THROWS`: the identifier before the
/// parameter list.
fn marked_helpers(header: &str) -> std::collections::HashSet<&str> {
    header
        .lines()
        .filter_map(|line| line.strip_prefix("KT_NEVER_THROWS "))
        .filter_map(|declaration| {
            let before_parameters = declaration.split('(').next()?;
            before_parameters
                .rsplit(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .find(|word| !word.is_empty())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    /// A helper marked `KT_NEVER_THROWS` must not record an exception, or generated code would
    /// carry on after it as though nothing had happened. This reads each marked definition and
    /// rejects one that names `kt_throw` or the pending slot itself. It cannot follow a call into
    /// another helper, so a marker still needs to be removed by hand when a callee starts to throw.
    #[test]
    fn a_helper_marked_never_throws_does_not_throw() {
        let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime");
        let sources: Vec<String> = std::fs::read_dir(&runtime)
            .expect("read the runtime directory")
            .map(|entry| entry.expect("a directory entry").path())
            .filter(|path| path.extension().is_some_and(|extension| extension == "c"))
            .map(|path| std::fs::read_to_string(path).expect("read a runtime source"))
            .collect();
        let marked = super::marked_helpers(super::HEADER);
        assert_eq!(marked.len(), 29, "the marked helpers: {marked:?}");
        for name in marked {
            let definition = format!("{name}(");
            let body = sources
                .iter()
                .find_map(|source| {
                    definition_body(source, &definition)
                        .or_else(|| macro_generated_definition(source, name))
                })
                .unwrap_or_else(|| panic!("no definition of `{name}` in the runtime"));
            assert!(
                !body.contains("kt_throw") && !body.contains("kt_pending"),
                "`{name}` is marked KT_NEVER_THROWS but its body raises an exception"
            );
        }
    }

    /// An object takes the function of the smallest size class that holds it, and one larger than
    /// every class the general function.
    #[test]
    fn an_object_takes_the_allocation_function_of_its_size_class() {
        assert_eq!(super::allocation_function(1), Some("kt_gc_allocate_16"));
        assert_eq!(super::allocation_function(16), Some("kt_gc_allocate_16"));
        assert_eq!(super::allocation_function(17), Some("kt_gc_allocate_32"));
        assert_eq!(super::allocation_function(64), Some("kt_gc_allocate_64"));
        assert_eq!(super::allocation_function(65), Some("kt_gc_allocate_96"));
        assert_eq!(
            super::allocation_function(2048),
            Some("kt_gc_allocate_2048")
        );
        assert_eq!(super::allocation_function(2049), None);
    }

    /// The line of a macro that defines `name` once per type, as `kt_compare_##suffix` does for
    /// `kt_compare_int`, `kt_compare_long` and the rest: the macro's own text stands for each.
    fn macro_generated_definition<'a>(source: &'a str, name: &str) -> Option<&'a str> {
        let (stem, _) = name.rsplit_once('_')?;
        let pattern = format!("{stem}_##");
        source
            .lines()
            .find(|line| line.contains(&pattern) && line.contains('{'))
    }

    /// The braces of the function whose definition starts at `definition` (name and open
    /// parenthesis), or `None` when `source` only declares or calls it.
    fn definition_body<'a>(source: &'a str, definition: &str) -> Option<&'a str> {
        let (start, _) = source.match_indices(definition).find(|(index, _)| {
            let named_whole = source[..*index]
                .chars()
                .next_back()
                .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
            let rest = &source[*index..];
            let line_end = rest.find('\n').unwrap_or(rest.len());
            named_whole && rest[..line_end].trim_end().ends_with('{')
        })?;
        let open = start + source[start..].find('{')?;
        let mut depth = 0usize;
        for (offset, c) in source[open..].char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(&source[open..open + offset]);
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// A C driver needs only the public runtime declarations and the system interface.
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
        let runtime = Path::new(env!("CARGO_MANIFEST_DIR")).join("runtime");
        // Only the exposed headers, in a directory of their own: a header that quietly includes an
        // internal one is found here only if that one is exposed too.
        let exposed = directory.join("exposed");
        std::fs::create_dir_all(&exposed).expect("create the exposed header directory");
        for header in [
            "krusty_rt.h",
            "krusty_sys.h",
            "krusty_darwin_sys.h",
            "krusty_windows_sys.h",
        ] {
            std::fs::copy(runtime.join(header), exposed.join(header))
                .expect("copy an exposed header");
        }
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
                .arg(&exposed)
                .arg(&program)
                .output()
                .expect("run the runtime compiler");
            assert!(
                output.status.success(),
                "{triple}: a program including only the exposed headers must compile:\n{}",
                String::from_utf8_lossy(&output.stderr)
            );
        }
        check_windows_console_streams(compiler, &runtime, &directory);
        let _ = std::fs::remove_dir_all(&directory);
        check_macos_and_windows_process_imports(compiler, &runtime);
    }

    fn check_windows_console_streams(compiler: &str, runtime: &Path, directory: &Path) {
        let executable = directory
            .join("console_io")
            .with_extension(std::env::consts::EXE_EXTENSION);
        let built = Command::new(compiler)
            .args(["-std=c11", "-Wall", "-Werror"])
            .arg("-I")
            .arg(runtime)
            .arg(runtime.join("tests/windows_console.c"))
            .arg("-o")
            .arg(&executable)
            .output()
            .expect("compile the console I/O probe");
        assert!(
            built.status.success(),
            "console I/O probe did not compile:
{}",
            String::from_utf8_lossy(&built.stderr)
        );
        let run = Command::new(executable)
            .output()
            .expect("run the console I/O probe");
        assert!(
            run.status.success(),
            "console I/O probe failed:
{}",
            String::from_utf8_lossy(&run.stderr)
        );
    }

    fn check_macos_and_windows_process_imports(compiler: &str, runtime: &Path) {
        let probe = r#"
#include "krusty_start.c"
#include "krusty_gc.c"
#include "krusty_threads.c"

void kt_platform_probe(void) {
    char *page = kt_map(65536);
    if (kt_sys_read(0, page, 2) != 2)
        kt_sys_exit(1);
    kt_sys_write(1, page, 2);
    kt_protect_none(page, 65536);
    kt_unmap(page, 65536);
    kt_sys_exit(0);
}
"#;
        for (triple, imports) in [
            (
                "arm64-apple-macos11",
                &[
                    "_mmap",
                    "_mprotect",
                    "_munmap",
                    "_read",
                    "_write",
                    "__exit",
                    "___error",
                    "_kt_process_start",
                    "_clock_gettime_nsec_np",
                    "_pthread_create",
                    "_pthread_join",
                    "_pthread_threadid_np",
                    "_os_unfair_lock_lock",
                    "_os_unfair_lock_unlock",
                ][..],
            ),
            (
                "x86_64-pc-windows-msvc",
                &[
                    "__imp_VirtualAlloc",
                    "__imp_VirtualProtect",
                    "__imp_VirtualFree",
                    "__imp_ReadFile",
                    "__imp_WriteFile",
                    "__imp_GetConsoleMode",
                    "__imp_ReadConsoleW",
                    "__imp_WriteConsoleW",
                    "__imp_MultiByteToWideChar",
                    "__imp_GetStdHandle",
                    "__imp_GetLastError",
                    "__imp_ExitProcess",
                    "__imp_GetCommandLineW",
                    "__imp_CommandLineToArgvW",
                    "__imp_GetEnvironmentStringsW",
                    "__imp_FreeEnvironmentStringsW",
                    "__imp_LocalFree",
                    "__imp_WideCharToMultiByte",
                    "__imp_QueryPerformanceCounter",
                    "__imp_QueryPerformanceFrequency",
                    "__imp_CreateThread",
                    "__imp_WaitForSingleObject",
                    "__imp_CloseHandle",
                    "__imp_GetCurrentThreadId",
                    "__imp_AcquireSRWLockExclusive",
                    "__imp_ReleaseSRWLockExclusive",
                    "_fltused",
                ],
            ),
        ] {
            use std::io::Write;
            use std::process::Stdio;

            let mut child = Command::new(compiler)
                .arg(format!("--target={triple}"))
                .args(["-std=c11", "-ffreestanding", "-Wall", "-Werror", "-O2"])
                .arg("-I")
                .arg(runtime)
                .args(["-x", "c", "-", "-S", "-o", "-"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
                .expect("run the runtime compiler");
            child
                .stdin
                .take()
                .expect("open compiler stdin")
                .write_all(probe.as_bytes())
                .expect("send the runtime probe");
            let output = child
                .wait_with_output()
                .expect("wait for the runtime compiler");
            assert!(
                output.status.success(),
                "{triple}: {}",
                String::from_utf8_lossy(&output.stderr)
            );

            let assembly = String::from_utf8(output.stdout).expect("compiler assembly is UTF-8");
            let symbols = || assembly.split(|ch: char| !ch.is_ascii_alphanumeric() && ch != '_');
            assert!(
                !symbols().any(|token| token == "_start"),
                "{triple}: found the Linux kernel entry"
            );
            for import in imports {
                assert!(
                    symbols().any(|token| token == *import),
                    "{triple}: missing platform import {import}"
                );
            }
        }
    }
}

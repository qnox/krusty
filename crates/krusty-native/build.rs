//! Prebuild the native runtime.
//!
//! krusty emits no C: a user's program is lowered to machine code by krusty's own code generator and
//! linked by krusty's own linker. The runtime that program links against — allocator, collector,
//! object model, syscalls, `_start` — is written in freestanding C under `runtime/`, and
//! this script compiles it **once, here, when krusty itself is built**, for every supported target,
//! so that the objects can be embedded in the compiler and a user's build needs nothing but krusty.
//! That is exactly how Go ships its runtime: compiled by the toolchain into archives that travel
//! with the distribution, never rebuilt by the user.
//!
//! The one consequence is that building *krusty* needs a C cross-compiler. `clang` targets every
//! architecture from one host with no sysroot, because the runtime is freestanding, so every target
//! is buildable from any host. When no clang is available, krusty still builds — with no prebuilt
//! runtime, the native backend reports that plainly instead of failing somewhere inside a link.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::Command;

// Rerunning a script does not recompile it. Include checkout identity in this script's dep-info.
const _: Option<&str> = option_env!("KRUSTY_BUILD_CHECKOUT");

// The supported targets, their triples, ELF machines and runtime flags. The compiler reads the same
// module, so the targets built here are the targets it names.
#[path = "../../src/native_target/contract.rs"]
mod target_contract;

/// Flags every target compiles with. The objects are embedded in krusty and linked into a user's
/// program, so their bytes must not depend on how the HOST's clang was configured: a distribution
/// that turns the stack protector on by default would otherwise leave `__stack_chk_fail` undefined
/// in a runtime nothing links a libc into, and unwind tables are data nothing reads.
const COMMON_FLAGS: &[&str] = &[
    "-std=c11",
    "-ffreestanding",
    "-nostdlib",
    "-fno-pic",
    "-fno-stack-protector",
    "-fno-asynchronous-unwind-tables",
    "-fno-unwind-tables",
    // One section per function, so the linker can tell which runtime functions a program reaches
    // (the runtime is linked whole, and a definition being present is not a use).
    "-ffunction-sections",
    // The same for data, so that a reference to a variable names that variable and not the section
    // that happens to hold it (`runtime_entries` reads the objects to see which functions reach which
    // globals).
    "-fdata-sections",
    // The stack a throwable carries is found by following frame pointers, so the runtime's own
    // frames keep them.
    "-fno-omit-frame-pointer",
    "-fno-optimize-sibling-calls",
    // Without it `__builtin_sqrt` also calls the libm `sqrt`, to set `errno`; there is no libm.
    "-fno-math-errno",
    "-O2",
    "-c",
];

const SOURCES: &[&str] = &[
    "krusty_rt.c",
    "krusty_string_search.c",
    "krusty_string_builder_insert.c",
    "krusty_string_builder_sequence.c",
    "krusty_unsigned_arrays.c",
    "krusty_collections.c",
    "krusty_maps.c",
    "krusty_classes.c",
    "krusty_type_reflection.c",
    "krusty_lang.c",
    "krusty_stack_trace.c",
    "krusty_appendable.c",
    "krusty_fp.c",
    "krusty_regex_decomposition.c",
    "krusty_regex_decomposition_data.c",
    "krusty_math_data.c",
    "krusty_math_exp.c",
    "krusty_math_expf.c",
    "krusty_math_log.c",
    "krusty_math_logf.c",
    "krusty_math_pow.c",
    "krusty_math_powf.c",
    "krusty_math_atan.c",
    "krusty_math_round.c",
    "krusty_math_log10.c",
    "krusty_math_log2.c",
    "krusty_math_log1p.c",
    "krusty_math_expm1.c",
    "krusty_math_hyperbolic.c",
    "krusty_math_inverse_hyperbolic.c",
    "krusty_math_cbrt.c",
    "krusty_math_hypot.c",
    "krusty_math_trigonometry.c",
    "krusty_math_trigonometry_data.c",
    "krusty_math_trigonometryf.c",
    "krusty_math_asin_acos.c",
    "krusty_math_inverse_trigonometryf.c",
    "krusty_math_exact.c",
    "krusty_math_sign.c",
    "krusty_gc.c",
    "krusty_threads.c",
    "krusty_workers.c",
    "krusty_platform.c",
    "krusty_start.c",
    "krusty_posix_thread.c",
    "krusty_posix_io.c",
    "krusty_posix_net.c",
    "krusty_posix_process.c",
    "krusty_posix_string.c",
    "krusty_posix_sort.c",
];
const HEADERS: &[&str] = &[
    "krusty_sys.h",
    "krusty_darwin_sys.h",
    "krusty_windows_sys.h",
    "krusty_windows_start.h",
    "krusty_darwin_threads.h",
    "krusty_windows_threads.h",
    "krusty_math.h",
    "krusty_math_trigonometry.h",
    "krusty_rt.h",
    "krusty_internal.h",
    "krusty_posix.h",
];

fn main() {
    if let Err(error) = publish_generator_identity() {
        eprintln!("{error}");
        std::process::exit(1);
    }
    if let Err(error) = prebuild_runtime() {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

/// Publishes `KRUSTY_PLATFORM_GENERATOR`, which names what makes krusty's platform libraries: the
/// interop library generator (`src/cinterop`, which also records the C library's link facts) and
/// the script that drives it. A library made by another generator is not the one this krusty would
/// make, so each carries this value and a reader refuses a library whose value differs.
fn publish_generator_identity() -> Result<(), String> {
    let script = Path::new("../../scripts/platform-libraries.sh");
    let mut files = Vec::new();
    collect_files(Path::new("src/cinterop"), &mut files)?;
    files.push(script.to_path_buf());
    // Each file by a name spelled with `/` whatever the host's separator is, sorted by that name: a
    // release packages libraries made on one host with executables built on another, and both
    // must name the same generator.
    let mut named: Vec<(String, PathBuf)> = files
        .into_iter()
        .map(|file| {
            let name = file
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            (name, file)
        })
        .collect();
    named.sort();
    // FNV-1a over each file's name and bytes: this detects a changed generator, nothing more.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut absorb = |bytes: &[u8]| {
        for byte in bytes {
            hash ^= u64::from(*byte);
            hash = hash.wrapping_mul(0x0100_0000_01b3);
        }
    };
    for (name, file) in &named {
        println!("cargo:rerun-if-changed={}", file.display());
        let contents = std::fs::read(file)
            .map_err(|error| format!("cannot read {}: {error}", file.display()))?;
        absorb(name.as_bytes());
        absorb(&contents);
    }
    println!("cargo:rerun-if-changed=src/cinterop");
    println!("cargo:rustc-env=KRUSTY_PLATFORM_GENERATOR={hash:016x}");
    Ok(())
}

/// Every file below `directory`, which is read in a fixed order by the caller's sort.
fn collect_files(directory: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let entries = std::fs::read_dir(directory)
        .map_err(|error| format!("cannot read {}: {error}", directory.display()))?;
    for entry in entries {
        let path = entry
            .map_err(|error| format!("cannot read {}: {error}", directory.display()))?
            .path();
        if path.is_dir() {
            collect_files(&path, files)?;
        } else {
            files.push(path);
        }
    }
    Ok(())
}

fn prebuild_runtime() -> Result<(), String> {
    let runtime_dir = Path::new("runtime");
    for file in SOURCES.iter().chain(HEADERS) {
        println!(
            "cargo:rerun-if-changed={}",
            runtime_dir.join(file).display()
        );
    }
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=../../src/native_target/contract.rs");
    // Relative source mtimes alone cannot identify an older sibling checkout in a shared target.
    println!("cargo:rerun-if-env-changed=KRUSTY_BUILD_CHECKOUT");
    println!("cargo:rerun-if-env-changed=KRUSTY_RUNTIME_CC");

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let compiler = std::env::var("KRUSTY_RUNTIME_CC").unwrap_or_else(|_| "clang".to_string());
    // Published to the crate, so a test that compiles against the runtime's headers asks the very
    // compiler that built the embedded runtime rather than resolving its own.
    println!("cargo:rustc-env=KRUSTY_RUNTIME_COMPILER={compiler}");

    let mut generated = String::new();
    generated.push_str("// Generated by build.rs: the native runtime, prebuilt per target.\n");
    // `RuntimeObject` is the including module's `(file name, bytes)` pair.
    generated.push_str("pub const PREBUILT: &[(crate::NativeTarget, &[RuntimeObject])] = &[\n");

    let mut built_any = false;
    let mut compiler_missing = false;
    for (arch, os) in target_contract::SUPPORTED {
        let triple = target_contract::triple(arch, os);
        // Every object is checked against the target's ELF machine: a `KRUSTY_RUNTIME_CC` wrapper
        // that adds its own `--target` would otherwise file one architecture's code under
        // another's name without a single failed step.
        let machine = arch.elf_machine();
        // Filed under the whole target, not the architecture alone: two supported targets that
        // share an architecture must not share, or overwrite, one directory.
        let target_dir =
            out_dir
                .join("runtime")
                .join(format!("{}-{}", os.triple_name(), arch.triple_name()));
        std::fs::create_dir_all(&target_dir).expect("create runtime output directory");
        let mut objects = Vec::new();
        for source in SOURCES {
            let object = target_dir.join(Path::new(source).with_extension("o"));
            let status = Command::new(&compiler)
                .arg(format!("--target={triple}"))
                .args(COMMON_FLAGS)
                .args(arch.runtime_cflags())
                .arg("-I")
                .arg(runtime_dir)
                .arg("-o")
                .arg(&object)
                .arg(runtime_dir.join(source))
                .status();
            match status {
                Ok(status) if status.success() => {
                    if let Err(problem) = check_object(&object, machine, arch.max_page_size()) {
                        return Err(format!(
                            "native runtime: `{compiler}` built `{source}` for `{triple}` as {problem}"
                        ));
                    }
                    objects.push(object)
                }
                Ok(status) => {
                    return Err(format!(
                        "native runtime: `{compiler}` failed compiling `{source}` for `{triple}` \
                         ({status})"
                    ));
                }
                Err(error) if error.kind() == ErrorKind::NotFound => {
                    println!(
                        "cargo:warning=native runtime: compiler `{compiler}` was not found; no native \
                         target will be available. Install clang, or set KRUSTY_RUNTIME_CC."
                    );
                    compiler_missing = true;
                    break;
                }
                Err(error) => {
                    return Err(format!(
                        "native runtime: cannot run compiler `{compiler}` for `{triple}` on `{source}`: \
                         {error}"
                    ));
                }
            }
        }
        // A compiler that cannot be started fails the same way for every target: one warning.
        if compiler_missing {
            break;
        }
        built_any = true;
        generated.push_str(&format!(
            "    (crate::NativeTarget::new(crate::Arch::{arch:?}, \
             crate::Os::{os:?}), &[\n"
        ));
        for object in &objects {
            let name = object.file_name().unwrap().to_string_lossy();
            generated.push_str(&format!(
                "        ({name:?}, include_bytes!({:?})),\n",
                object.display().to_string()
            ));
        }
        generated.push_str("    ]),\n");
    }
    generated.push_str("];\n");
    generated.push_str(&format!(
        "/// Whether any target's runtime was prebuilt (a C compiler was available when krusty was built).\n\
         pub const AVAILABLE: bool = {built_any};\n"
    ));
    generated.push_str(&format!(
        "/// The runtime sources every target's objects were compiled from, in the table's order. Only\n\
         /// the test that checks the table against them reads it.\n\
         #[cfg(test)]\n\
         pub const SOURCES: &[&str] = &{SOURCES:?};\n"
    ));
    std::fs::write(out_dir.join("prebuilt_runtime.rs"), generated)
        .expect("write prebuilt_runtime.rs");
    // With no compiler found, installing one is what should bring the runtime back, and that is a
    // change to `PATH`. Watched only then: a build that has its runtime must not rebuild the compiler
    // every time a shell with a different `PATH` runs cargo.
    if compiler_missing {
        println!("cargo:rerun-if-env-changed=PATH");
    }
    Ok(())
}

/// The ELF identity of a freshly compiled object: a 64-bit little-endian relocatable for `machine`
/// whose loaded sections ask for no more alignment than `max_page_size`, the most krusty's linker
/// can give on the target (it starts the writable segment on such a page). `Err` names what it is
/// instead: an object the linker would refuse is a target that cannot link, and saying so here
/// names the cause where it arises rather than at every link.
fn check_object(object: &Path, machine: u16, max_page_size: u64) -> Result<(), String> {
    let bytes = std::fs::read(object).map_err(|error| format!("an unreadable file ({error})"))?;
    if bytes.len() < 20 || &bytes[..4] != b"\x7fELF" {
        return Err("something that is not ELF".to_string());
    }
    if bytes[4] != 2 || bytes[5] != 1 {
        return Err(format!(
            "ELF class {} / data encoding {}, not 64-bit little-endian",
            bytes[4], bytes[5]
        ));
    }
    let kind = u16::from_le_bytes([bytes[16], bytes[17]]);
    if kind != 1 {
        return Err(format!("ELF type {kind}, not a relocatable object"));
    }
    let found = u16::from_le_bytes([bytes[18], bytes[19]]);
    if found != machine {
        return Err(format!("code for ELF machine {found}, not {machine}"));
    }
    // A little-endian field of `width` bytes at `at`, read only if the file holds all of it.
    let field = |at: u64, width: usize| {
        usize::try_from(at)
            .ok()
            .and_then(|at| bytes.get(at..at.checked_add(width)?))
            .map(|field| {
                field
                    .iter()
                    .rev()
                    .fold(0u64, |value, byte| value << 8 | u64::from(*byte))
            })
            .ok_or_else(|| "an ELF object whose section headers are cut short".to_string())
    };
    const SHF_ALLOC: u64 = 2;
    let (table, entry_size, count) = (field(0x28, 8)?, field(0x3a, 2)?, field(0x3c, 2)?);
    for index in 0..count {
        let header = table.saturating_add(index * entry_size);
        let flags = field(header.saturating_add(0x08), 8)?;
        let align = field(header.saturating_add(0x30), 8)?;
        if flags & SHF_ALLOC != 0 && align > max_page_size {
            return Err(format!(
                "an object with a section aligned to {align:#x} bytes, more than the target's \
                 {max_page_size:#x}-byte maximum page size"
            ));
        }
    }
    Ok(())
}

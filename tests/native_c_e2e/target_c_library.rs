//! The target C library named in an interop library's `linkerOpts`.
//!
//! PLATFORM-SPECIFIC: building an interop KLIB from Kotlin/Native's `posix.def` link options and
//! the static image a program against it links to exist only on the Native target. The JVM has no
//! counterpart for either.
//!
//! Kotlin/Native's `platformDef/linux_x64/posix.def` names glibc's own libraries in its
//! `linkerOpts` (`-lresolv -lm -lpthread -lutil -lcrypt -lrt`). They are the target's C library,
//! which a program that links no other C library does not import: the runtime serves its
//! `platform.posix` calls, and the program stays static.

use std::path::Path;
use std::process::Command;

use krusty::backend::Backend as _;
use krusty::diag::DiagSink;
use krusty::source::SourceInput;
use krusty_native::{Arch, CraneliftBackend, Entry, NativeTarget};

use super::common;
use krusty::features::Session;

const SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import platform.posix.pthread_self

fun box(): String = if (pthread_self() != 0UL) \"OK\" else \"no thread\"
";

/// `PT_INTERP`, the program header that names a dynamic image's loader.
const PT_INTERP: u32 = 3;

/// The type of each program header of the ELF64 little-endian image `image`.
fn program_header_types(image: &[u8]) -> Vec<u32> {
    let half = |at: usize| u16::from_le_bytes([image[at], image[at + 1]]) as usize;
    let offset = u64::from_le_bytes(image[0x20..0x28].try_into().expect("e_phoff")) as usize;
    let (size, count) = (half(0x36), half(0x38));
    (0..count)
        .map(|index| {
            let at = offset + index * size;
            u32::from_le_bytes(image[at..at + 4].try_into().expect("p_type"))
        })
        .collect()
}

#[test]
fn posix_def_linker_options_name_the_target_c_library_and_its_program_stays_static() {
    let Some(target) = NativeTarget::host()
        .filter(|target| target.arch == Arch::X86_64 && krusty_native::can_link(*target))
    else {
        return;
    };
    let Some(stdlib) = krusty::toolchain::kotlin_stdlib_klib(
        krusty::compilation_target::CompilationTarget::Native,
    ) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "required Native stdlib KLIB is unavailable"
        );
        return;
    };
    let scratch = common::scratch_dir().expect("a scratch directory");
    let klib = scratch.join("posix.klib");
    let built = Command::new(common::krusty_binary())
        .arg("cinterop")
        .arg("-def")
        .arg(
            Path::new(krusty::toolchain::checkout_root())
                .join("tests/fixtures/native_cinterop/posix_linker_options.def"),
        )
        .arg("-Xccall-mode")
        .arg("direct")
        .arg("-Xmodule-name")
        .arg("org.jetbrains.kotlin.native.platform.posix")
        .arg("-o")
        .arg(&klib)
        .output()
        .expect("run krusty cinterop");
    assert_eq!(
        (
            built.status.code(),
            String::from_utf8_lossy(&built.stdout).into_owned(),
            String::from_utf8_lossy(&built.stderr).into_owned()
        ),
        (Some(0), String::new(), String::new()),
        "krusty cinterop builds the posix KLIB silently"
    );

    let (libraries, imports) = krusty_native::NativeKlibInputs::open(
        &[
            krusty::klib_libraries::KlibLibraryInput::dependency(klib),
            krusty::klib_libraries::KlibLibraryInput::platform_stdlib(
                stdlib,
                krusty::klib_libraries::KlibStdlibSemantics::Native,
            ),
        ],
        target,
        krusty::klib_libraries::KlibSignatureLink::default(),
    )
    .expect("assemble the posix KLIB and Native stdlib KLIB once")
    .into_parts();
    assert_eq!(
        imports
            .iter()
            .map(|library| library.soname().to_owned())
            .collect::<Vec<_>>(),
        ["libc.so.6", "libpthread.so.0", "libdl.so.2"],
        "the target C library is offered, and a program is dynamic only when it needs a name from it"
    );

    let inputs = [SourceInput::kotlin(SOURCE).with_file_stem("posixThread")];
    let stems = ["posixThread".to_owned()];
    let mut diags = DiagSink::new();
    let backend = CraneliftBackend::new(target)
        .with_entry(Entry::Box)
        .verified();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(backend.compilation_target(), Box::new(libraries)),
        &Session::new(krusty::features::LangFeatures::from_environment(), "posix"),
        &mut diags,
    );
    let artifacts = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    assert_eq!(
        diags.render_all(
            &[("posixThread.kt", SOURCE)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        ""
    );
    let objects = artifacts
        .iter()
        .filter(|(name, _)| name.ends_with(".o"))
        .map(|(_, bytes)| bytes.as_slice())
        .collect::<Vec<_>>();
    let image = krusty_native::link_program_with_libraries(&objects, &imports, target)
        .expect("link the Native program");
    assert!(
        !program_header_types(&image).contains(&PT_INTERP),
        "a program that imports no C library is static and names no loader"
    );
    let executable = scratch.join("program");
    std::fs::write(&executable, image).expect("write the Native program");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755))
            .expect("make the Native program executable");
    }
    let output = common::run_freshly_written(Command::new(&executable).env_clear())
        .expect("run the Native program");
    assert_eq!(
        (
            output.status.code(),
            String::from_utf8_lossy(&output.stdout).into_owned(),
            String::from_utf8_lossy(&output.stderr).into_owned()
        ),
        (
            Some(0),
            format!("{}OK", krusty_native::BOX_RESULT_FRAME),
            String::new()
        ),
        "the runtime serves `pthread_self` in the static program"
    );
}

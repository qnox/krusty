//! krusty's own build of a Kotlin/Native platform library, read wherever a program names the stock
//! one.
//!
//! PLATFORM-SPECIFIC: Kotlin/Native's platform libraries are Native interop libraries; no other
//! target has them. The stand-in is built from `tests/fixtures/native_cinterop/platform_standin.def`
//! twice under the posix module name: once by the distribution's `cinterop` in indirect mode, as
//! the distribution's platform libraries are made (the stock library, which calls C only through
//! bridge stubs krusty does not read) and once by `krusty cinterop` with one
//! declaration hidden (krusty's direct-mode replacement).

use std::path::{Path, PathBuf};
use std::process::Command;

use krusty::backend::Backend as _;
use krusty::diag::DiagSink;
use krusty::klib_libraries::{KlibLibraryInput, KlibSignatureLink, KlibStdlibSemantics};
use krusty::source::SourceInput;
use krusty_native::{
    Arch, CraneliftBackend, Entry, NativeKlibInputs, NativeTarget, PlatformLibraries,
};

use super::common;
use krusty::features::Session;

const POSIX: &str = "org.jetbrains.kotlin.native.platform.posix";

/// The only declaration the stock stand-in makes and krusty's replacement does not, as
/// `klib dump-metadata-signatures` lists it.
const STOCK_ONLY: &str =
    "platform.posix/krusty_standin_stock_only|krusty_standin_stock_only(){}[100]";

const SUM_SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import platform.posix.krusty_standin_sum

fun box(): String = if (krusty_standin_sum(19, 23) == 42) \"OK\" else \"wrong\"
";

const STOCK_ONLY_LIBRARY: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
package standin.user

import platform.posix.krusty_standin_stock_only

fun stockOnly(): Int = krusty_standin_stock_only()
";

const STOCK_ONLY_SOURCE: &str = "\
import standin.user.stockOnly

fun box(): String = if (stockOnly() == 7) \"OK\" else \"wrong\"
";

fn fixtures() -> PathBuf {
    Path::new(krusty::toolchain::checkout_root()).join("tests/fixtures/native_cinterop")
}

/// The host target, when it can link a Native program and Kotlin/Native and its stdlib KLIB are
/// provisioned.
fn provisioned() -> Option<(NativeTarget, PathBuf)> {
    let target = NativeTarget::host()
        .filter(|target| target.arch == Arch::X86_64 && krusty_native::can_link(*target))?;
    let stdlib = krusty::toolchain::kotlin_stdlib_klib(
        krusty::compilation_target::CompilationTarget::Native,
    );
    let (Some(stdlib), Some(_)) = (
        stdlib,
        crate::reference_recording_support::kotlin_native_root(),
    ) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "required Native stdlib KLIB and Kotlin/Native distribution are unavailable"
        );
        return None;
    };
    Some((target, stdlib))
}

/// The stand-in's header in a directory of its own, for both producers' header search.
fn include(work: &Path) -> PathBuf {
    let include = work.join("include");
    std::fs::create_dir_all(&include).expect("create the include directory");
    std::fs::copy(
        fixtures().join("platform_standin.h"),
        include.join("platform_standin.h"),
    )
    .expect("copy the stand-in header");
    include
}

/// Kotlin/Native's own build of the stand-in: the stock library, which like Kotlin/Native's
/// platform libraries reaches C only through bridges (`-Xccall-mode indirect`).
fn stock(work: &Path, include: &Path) -> PathBuf {
    common::kotlin_native_cinterop(
        &fixtures().join("platform_standin.def"),
        include,
        &[
            "-compiler-option",
            &format!("-I{}", include.display()),
            "-Xmodule-name",
            POSIX,
            "-Xccall-mode",
            "indirect",
        ],
        &work.join("stock"),
    )
}

/// The signatures only `stock` declares, written where `krusty cinterop` reads them: every one
/// Kotlin/Native lists for it, less the ones krusty's replacement declares.
fn stock_only_signatures(work: &Path, stock: &Path) -> PathBuf {
    // Before 2.5 the tool lists a C-interop library's signatures as `dump-metadata-signatures`.
    // From 2.5 `dump-signatures` does, under a `// Declared signatures: N` header and before a
    // second list of the signatures the library consumes.
    let listed = if krusty::kotlin_version::environment_release()
        >= krusty::kotlin_version::KotlinVersion::V2_5_0
    {
        let output = common::klib_tool_output("dump-signatures", stock);
        let mut declared = output.lines();
        assert!(
            declared
                .next()
                .is_some_and(|header| header.starts_with("// Declared signatures: ")),
            "the declared list comes first:\n{output}"
        );
        declared
            .take_while(|line| !line.starts_with("//"))
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        common::klib_tool_output("dump-metadata-signatures", stock)
    };
    assert_eq!(
        listed.lines().collect::<Vec<_>>(),
        [
            "platform.posix/krusty_standin_stock_only|krusty_standin_stock_only(){}[100]",
            "platform.posix/krusty_standin_sum|krusty_standin_sum(kotlin.Int;kotlin.Int){}[100]",
        ],
        "Kotlin/Native declares both stand-in functions"
    );
    let path = work.join("stock_only_signatures");
    std::fs::write(&path, format!("{STOCK_ONLY}\n")).expect("write the stock-only signatures");
    path
}

/// krusty's replacement of the stand-in, from the `.def` file `def`, recording `stock_only`.
fn replacement(work: &Path, include: &Path, def: &Path, stock_only: Option<&Path>) -> PathBuf {
    let klib = work.join("replacement.klib");
    let mut command = Command::new(common::krusty_binary());
    command
        .arg("cinterop")
        .arg("-def")
        .arg(def)
        .arg("-compiler-option")
        .arg(format!("-I{}", include.display()))
        .arg("-compiler-option")
        .arg("-DKRUSTY_PLATFORM_REPLACEMENT")
        .args(["-Xmodule-name", POSIX]);
    if let Some(stock_only) = stock_only {
        command.arg("-Xstock-only-signatures").arg(stock_only);
    }
    let built = command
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
        "krusty cinterop builds the replacement silently"
    );
    klib
}

fn open(
    dependencies: &[&Path],
    stdlib: &Path,
    target: NativeTarget,
    replacement: &Path,
) -> Result<NativeKlibInputs, krusty_native::NativeKlibInputsOpenError> {
    let mut inputs = dependencies
        .iter()
        .map(|path| KlibLibraryInput::dependency(path.to_path_buf()))
        .collect::<Vec<_>>();
    inputs.push(KlibLibraryInput::platform_stdlib(
        stdlib.to_path_buf(),
        KlibStdlibSemantics::Native,
    ));
    let platform = PlatformLibraries::from_paths([replacement.to_path_buf()])
        .expect("read krusty's replacement");
    NativeKlibInputs::open_with_platform(&inputs, target, KlibSignatureLink::default(), &platform)
}

/// Compile `source` (file stem `stem`) against `inputs`: the objects, and every diagnostic
/// rendered.
fn compile(
    inputs: NativeKlibInputs,
    target: NativeTarget,
    stem: &str,
    source: &str,
) -> (Vec<Vec<u8>>, String) {
    let (libraries, imports) = inputs.into_parts();
    // `krusty cinterop` carries the target C library's exports in every library it makes: it is
    // offered to the link, and imported only for a name nothing else defines.
    assert_eq!(
        imports
            .iter()
            .map(|library| library.soname())
            .collect::<Vec<_>>(),
        ["libc.so.6", "libpthread.so.0", "libdl.so.2"],
        "the stand-in is offered the target C library only"
    );
    let sources = [SourceInput::kotlin(source).with_file_stem(stem)];
    let stems = [stem.to_owned()];
    let mut diags = DiagSink::new();
    let backend = CraneliftBackend::new(target)
        .with_entry(Entry::Box)
        .verified();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &sources,
        krusty::frontend::PlatformProvider::new(backend.compilation_target(), Box::new(libraries)),
        &Session::new(krusty::features::LangFeatures::from_environment(), stem),
        &mut diags,
    );
    let artifacts = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    let file = format!("{stem}.kt");
    let rendered = diags.render_all(
        &[(file.as_str(), source)],
        krusty::diag::DiagnosticNames::Hidden,
    );
    let objects = artifacts
        .into_iter()
        .filter(|(name, _)| name.ends_with(".o"))
        .map(|(_, bytes)| bytes)
        .collect();
    (objects, rendered)
}

fn c_compiler() -> String {
    if let Ok(compiler) = std::env::var("KRUSTY_RUNTIME_CC") {
        if !compiler.trim().is_empty() {
            return compiler;
        }
    }
    krusty_native::RUNTIME_COMPILER.to_owned()
}

/// The stand-in's `krusty_standin_sum`, as a freestanding object linked by hand.
fn sum_object(work: &Path) -> Vec<u8> {
    let source = work.join("standin.c");
    std::fs::write(
        &source,
        "int krusty_standin_sum(int a, int b) { return a + b; }\n",
    )
    .expect("write the C implementation");
    let object = work.join("standin.o");
    let output = Command::new(c_compiler())
        .args([
            "-std=c11",
            "-ffreestanding",
            "-nostdlib",
            "-fno-pic",
            "-fno-stack-protector",
            "-O0",
            "-c",
            "-o",
        ])
        .arg(&object)
        .arg(&source)
        .output()
        .expect("run the C compiler");
    assert!(
        output.status.success(),
        "the C implementation must compile:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    std::fs::read(object).expect("read the C implementation object")
}

#[test]
fn a_program_naming_the_stock_platform_library_calls_c_through_krustys_replacement() {
    let Some((target, stdlib)) = provisioned() else {
        return;
    };
    let work = common::scratch_dir().expect("a scratch directory");
    let include = include(&work);
    let stock = stock(&work, &include);
    let replacement = replacement(
        &work,
        &include,
        &fixtures().join("platform_standin.def"),
        None,
    );

    let inputs = open(&[&stock], &stdlib, target, &replacement)
        .expect("krusty's replacement stands in for the stock library");
    assert_eq!(
        inputs.module_name(&stock),
        Some(POSIX),
        "the selected stock path still names its module"
    );
    let (mut objects, diagnostics) = compile(inputs, target, "standinSum", SUM_SOURCE);
    assert_eq!(diagnostics, "");
    objects.push(sum_object(&work));
    let image = krusty_native::link_program(
        &objects.iter().map(Vec::as_slice).collect::<Vec<_>>(),
        target,
    )
    .expect("link the Native program");
    let executable = work.join("program");
    std::fs::write(&executable, image).expect("write the Native program");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755))
            .expect("make the Native program executable");
    }
    let output = common::run_freshly_written(Command::new(&executable).env_clear())
        .expect("run the Native program");
    assert!(output.status.success(), "exit {:?}", output.status.code());
    assert_eq!(
        String::from_utf8(output.stdout).expect("the Native output is UTF-8"),
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "the call reaches C directly through krusty's replacement"
    );
}

#[test]
fn a_replacement_whose_manifest_differs_from_the_stock_library_is_refused_by_field() {
    let Some((target, stdlib)) = provisioned() else {
        return;
    };
    let work = common::scratch_dir().expect("a scratch directory");
    let include = include(&work);
    let stock = stock(&work, &include);
    let def = work.join("platform_standin.def");
    std::fs::write(
        &def,
        format!(
            "{}excludedMacros = KRUSTY_NONE\n",
            std::fs::read_to_string(fixtures().join("platform_standin.def"))
                .expect("read the stand-in .def file")
        ),
    )
    .expect("write the diverging .def file");
    let replacement = replacement(&work, &include, &def, None);

    let refusal = match open(&[&stock], &stdlib, target, &replacement) {
        Ok(_) => panic!("a replacement with another excludedMacros must be refused"),
        Err(refusal) => refusal.to_string(),
    };
    assert_eq!(
        refusal,
        format!(
            "krusty's platform library {} cannot stand in for Kotlin/Native's `{POSIX}` at {}: \
             their manifests' `excludedMacros` differ (Kotlin/Native: absent, krusty: \
             `KRUSTY_NONE`)",
            replacement.display(),
            stock.display()
        )
    );
}

#[test]
fn a_library_body_calling_a_stock_only_declaration_is_declined_by_name() {
    let Some((target, stdlib)) = provisioned() else {
        return;
    };
    let work = common::scratch_dir().expect("a scratch directory");
    let include = include(&work);
    let stock = stock(&work, &include);
    let stock_only = stock_only_signatures(&work, &stock);
    let replacement = replacement(
        &work,
        &include,
        &fixtures().join("platform_standin.def"),
        Some(&stock_only),
    );
    let source = work.join("stockOnly.kt");
    std::fs::write(&source, STOCK_ONLY_LIBRARY).expect("write the library source");
    let user = common::kotlinc_native_library(
        &[&source],
        &[
            "-no-default-libs",
            "-library",
            stock.to_str().expect("a UTF-8 stock path"),
            "-module-name",
            "standin-user",
        ],
        &work.join("user"),
    );

    let inputs = open(&[&user, &stock], &stdlib, target, &replacement)
        .expect("krusty's replacement stands in for the stock library");
    let (objects, diagnostics) = compile(inputs, target, "stockOnly", STOCK_ONLY_SOURCE);
    assert!(objects.is_empty(), "a declined program emits no object");
    assert_eq!(
        diagnostics,
        format!(
            "stockOnly.kt:1:1: error: cannot lower a selected KLIB dependency body: the KLIB body of \
             `standin.user.stockOnly` (it calls `platform.posix.krusty_standin_stock_only`, which \
             Kotlin/Native's `{POSIX}` declares and krusty's platform library `{POSIX}` does not)\n\
             import standin.user.stockOnly\n\
             ^\n"
        )
    );
}

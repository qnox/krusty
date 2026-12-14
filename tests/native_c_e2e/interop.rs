//! Interop KLIB declarations selected through the Native KLIB provider and called with the C ABI.
//!
//! The first tests use a Kotlin/Native-built fixture, metadata-only, whose implementation is a
//! separate C object linked by hand. The last builds the interop KLIB with `krusty cinterop` from a
//! checked-in `.def` file and header, and links the program with the shared library that KLIB's
//! link facts name, as a program built against it links.

use std::path::{Path, PathBuf};
use std::process::Command;

use krusty::backend::Backend as _;
use krusty::diag::DiagSink;
use krusty::source::SourceInput;
use krusty::symbol_source::{SymbolNamespace, SymbolSource};
use krusty::types::type_name;
use krusty_native::{Arch, CraneliftBackend, Entry, NativeTarget};

use super::common;
use krusty::features::Session;

const SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import fixture.directc.krusty_fixture_sum

fun box(): String = if (krusty_fixture_sum(19, 23) == 42) \"OK\" else \"wrong\"
";

const POINTER_SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import fixture.directc.krusty_fixture_pointer

fun box(): String {
    val first = krusty_fixture_pointer(null)
    if (first == null) return \"null became a null\"
    if (first.rawValue.toLong() != 4096L) return \"null crossed as \" + first.rawValue.toLong()
    val second = krusty_fixture_pointer(first)
    if (second == null) return \"a pointer became a null\"
    if (second.rawValue.toLong() != 4097L) return \"a pointer crossed as \" + second.rawValue.toLong()
    return \"OK\"
}
";

/// The C implementation of `krusty_fixture_sum`.
pub(super) const SUM_IMPLEMENTATION: &str =
    "int krusty_fixture_sum(int left, int right) { return left + right; }\n";

/// The C implementation of `krusty_fixture_pointer`: a null argument answers address 4096 and any
/// other pointer the address one past it, so the result shows which address crossed.
pub(super) const POINTER_IMPLEMENTATION: &str = "\
void *krusty_fixture_pointer(void *value) {
    return value == 0 ? (void *)4096 : (void *)((char *)value + 1);
}
";

pub(super) struct Scratch(pub(super) PathBuf);

impl Scratch {
    pub(super) fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "krusty-native-cinterop-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).expect("create cinterop scratch directory");
        Self(path)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub(super) fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native_cinterop/direct_call.klib")
}

fn libraries(target: NativeTarget) -> Option<krusty_native::NativeKlibInputs> {
    let stdlib = krusty::toolchain::kotlin_stdlib_klib(
        krusty::compilation_target::CompilationTarget::Native,
    )?;
    Some(
        krusty_native::NativeKlibInputs::open(
            &[
                krusty::klib_libraries::KlibLibraryInput::dependency(fixture()),
                krusty::klib_libraries::KlibLibraryInput::platform_stdlib(
                    stdlib,
                    krusty::klib_libraries::KlibStdlibSemantics::Native,
                ),
            ],
            target,
            krusty::klib_libraries::KlibSignatureLink::default(),
        )
        .expect("open the cinterop fixture and Native stdlib KLIBs"),
    )
}

pub(super) fn c_compiler() -> Option<String> {
    if let Ok(compiler) = std::env::var("KRUSTY_RUNTIME_CC") {
        if !compiler.trim().is_empty() {
            return Some(compiler);
        }
    }
    ["clang", "cc", "gcc"].into_iter().find_map(|candidate| {
        Command::new(candidate)
            .arg("--version")
            .output()
            .ok()
            .filter(|output| output.status.success())
            .map(|_| candidate.to_owned())
    })
}

pub(super) fn c_object(compiler: &str, scratch: &Path, implementation: &str) -> Vec<u8> {
    let source = scratch.join("direct_call.c");
    std::fs::write(&source, implementation).expect("write the C implementation");
    let object = scratch.join("direct_call.o");
    let output = Command::new(compiler)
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
fn a_real_interop_klib_publishes_and_calls_its_exact_direct_c_target() {
    let Some(target) = NativeTarget::host()
        .filter(|target| target.arch == Arch::X86_64 && krusty_native::can_link(*target))
    else {
        return;
    };
    let Some(inputs) = libraries(target) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "required Native stdlib KLIB is unavailable"
        );
        return;
    };

    let libraries = inputs.libraries();
    let symbols = libraries.symbols(
        SymbolNamespace::Package(type_name("fixture/directc")),
        "krusty_fixture_sum",
    );
    let [function] = symbols.callables.functions() else {
        panic!(
            "expected one fixture function, found {}",
            symbols.callables.functions().len()
        );
    };
    let identity = function
        .callable
        .external_identity
        .expect("the fixture declaration has a provider identity");
    let realization = libraries
        .external_callable(identity)
        .expect("the provider realizes its assigned identity");
    let Some(krusty::libraries::KlibDeclarationSignature::Public(signature)) =
        &realization.declaration_signature
    else {
        panic!("the fixture function has a public KLIB identity")
    };
    assert_eq!(signature.mask(), 4, "the exact identity is Native interop");
    assert_eq!(
        realization
            .direct_c_function
            .as_ref()
            .expect("the provider authenticated the direct C target")
            .symbol(),
        "krusty_fixture_sum"
    );
    let (libraries, imports) = inputs.into_parts();
    assert!(
        imports.is_empty(),
        "the hand-linked direct-call fixture names no C libraries"
    );

    let inputs = [SourceInput::kotlin(SOURCE).with_file_stem("directCall")];
    let stems = ["directCall".to_owned()];
    let mut diags = DiagSink::new();
    let backend = CraneliftBackend::new(target)
        .with_entry(Entry::Box)
        .verified();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(backend.compilation_target(), Box::new(libraries)),
        &Session::new(krusty::features::LangFeatures::from_environment(), "direct"),
        &mut diags,
    );
    let artifacts = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    assert_eq!(
        diags
            .diags
            .iter()
            .map(|diagnostic| diagnostic.msg.as_str())
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );

    let scratch = Scratch::new();
    let c = c_object(
        &c_compiler().expect("a host C compiler"),
        &scratch.0,
        SUM_IMPLEMENTATION,
    );
    let mut objects = artifacts
        .iter()
        .filter(|(name, _)| name.ends_with(".o"))
        .map(|(_, bytes)| bytes.as_slice())
        .collect::<Vec<_>>();
    objects.push(&c);
    let image = krusty_native::link_program(&objects, target).expect("link the Native program");
    let executable = scratch.0.join("program");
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
    let stdout = String::from_utf8(output.stdout).expect("the Native output is UTF-8");
    assert_eq!(
        stdout,
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "the direct C call answers through the real fixture"
    );
}

#[test]
fn an_authenticated_direct_c_pointer_crosses_a_values_ref_parameter_as_its_address() {
    let Some(target) = NativeTarget::host()
        .filter(|target| target.arch == Arch::X86_64 && krusty_native::can_link(*target))
    else {
        return;
    };
    let Some(inputs) = libraries(target) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "required Native stdlib KLIB is unavailable"
        );
        return;
    };

    let (libraries, imports) = inputs.into_parts();
    assert!(
        imports.is_empty(),
        "the direct-call fixture names no C libraries"
    );
    let inputs = [SourceInput::kotlin(POINTER_SOURCE).with_file_stem("directPointer")];
    let stems = ["directPointer".to_owned()];
    let mut diags = DiagSink::new();
    let backend = CraneliftBackend::new(target)
        .with_entry(Entry::Box)
        .verified();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(backend.compilation_target(), Box::new(libraries)),
        &Session::new(
            krusty::features::LangFeatures::from_environment(),
            "pointer",
        ),
        &mut diags,
    );
    let artifacts = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    assert_eq!(
        diags
            .diags
            .iter()
            .map(|diagnostic| diagnostic.msg.as_str())
            .collect::<Vec<_>>(),
        Vec::<&str>::new()
    );

    let scratch = Scratch::new();
    let c = c_object(
        &c_compiler().expect("a host C compiler"),
        &scratch.0,
        POINTER_IMPLEMENTATION,
    );
    let mut objects = artifacts
        .iter()
        .filter(|(name, _)| name.ends_with(".o"))
        .map(|(_, bytes)| bytes.as_slice())
        .collect::<Vec<_>>();
    objects.push(&c);
    let image = krusty_native::link_program(&objects, target).expect("link the Native program");
    let executable = scratch.0.join("program");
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
    let stdout = String::from_utf8(output.stdout).expect("the Native output is UTF-8");
    assert_eq!(
        stdout,
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "a null and a pointer cross a `CValuesRef` parameter as their addresses"
    );
}

const UNALLOCATED_VALUES_SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import fixture.directc.krusty_fixture_pointer
import kotlinx.cinterop.CValuesRef

fun box(values: CValuesRef<*>?): String {
    krusty_fixture_pointer(values)
    return \"OK\"
}
";

#[test]
fn a_values_ref_that_is_not_a_pointer_is_declined_by_name() {
    let Some(target) = NativeTarget::host()
        .filter(|target| target.arch == Arch::X86_64 && krusty_native::can_link(*target))
    else {
        return;
    };
    let Some(inputs) = libraries(target) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "required Native stdlib KLIB is unavailable"
        );
        return;
    };
    let (libraries, _) = inputs.into_parts();
    let inputs = [SourceInput::kotlin(UNALLOCATED_VALUES_SOURCE).with_file_stem("directValues")];
    let stems = ["directValues".to_owned()];
    let mut diags = DiagSink::new();
    let backend = CraneliftBackend::new(target).verified();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(backend.compilation_target(), Box::new(libraries)),
        &Session::new(krusty::features::LangFeatures::from_environment(), "values"),
        &mut diags,
    );
    let artifacts = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    assert!(artifacts.is_empty(), "a declined file must emit no object");
    assert_eq!(diags.diags.len(), 1, "one selected call declines once");
    assert_eq!(
        diags.render_all(
            &[("directValues.kt", UNALLOCATED_VALUES_SOURCE)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        "directValues.kt:6:5: error: krusty: the native backend does not support a call of the C function `krusty_fixture_pointer` passing a `kotlinx.cinterop.CValuesRef?` that is not a `CPointer` or `null` for `kotlinx.cinterop.CValuesRef?`, which needs a memory scope to allocate its pointer yet\n    krusty_fixture_pointer(values)\n    ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^\n"
    );
}

const SHARED_SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import fixture.sharedc.krusty_shared_scale
import fixture.sharedc.krusty_shared_sum
import fixture.sharedc.krusty_shared_total

fun box(): String {
    if (krusty_shared_sum(19, 23) != 42) return \"wrong sum\"
    if (krusty_shared_total(0) != 0) return \"wrong empty total\"
    if (krusty_shared_total(3, 20, 12.toByte(), 10.toShort()) != 42) return \"wrong total\"
    if (krusty_shared_total(8, 1, 2, 3, 4, 5, 6, 7, 8) != 36) return \"wrong stack total\"
    if (krusty_shared_scale(-3_000_000_000L, 3) != -9_000_000_000L) return \"wrong scale\"
    return \"OK\"
}
";

const SHARED_IMPLEMENTATION: &str = "\
#include <stdarg.h>
#include \"shared_call.h\"

int krusty_shared_total(int count, ...) {
    va_list values;
    va_start(values, count);
    int total = 0;
    for (int index = 0; index < count; index++) total += va_arg(values, int);
    va_end(values);
    return total;
}
int krusty_shared_sum(int left, int right) { return left + right; }
long long krusty_shared_scale(long long value, int factor) { return value * factor; }
";

/// The soname the `.def` file's `-lkrusty_shared_call` finds the implementation by.
const SHARED_LIBRARY: &str = "libkrusty_shared_call.so";

fn shared_fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/native_cinterop")
}

/// Build the C implementation of `shared_call.h` as the shared library [`SHARED_LIBRARY`] in
/// `directory`, named by that soname.
fn shared_library(compiler: &str, directory: &Path) {
    let source = directory.join("shared_call.c");
    std::fs::write(&source, SHARED_IMPLEMENTATION).expect("write the C implementation");
    let output = Command::new(compiler)
        .args(["-std=c11", "-O0", "-shared", "-fPIC", "-I"])
        .arg(shared_fixtures())
        .arg(format!("-Wl,-soname,{SHARED_LIBRARY}"))
        .arg("-o")
        .arg(directory.join(SHARED_LIBRARY))
        .arg(&source)
        .output()
        .expect("run the C compiler");
    assert!(
        output.status.success(),
        "the C implementation must build as a shared library:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn a_program_against_a_krusty_built_interop_klib_links_and_calls_its_shared_library() {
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
    if !native_sysroot_installed(target) {
        return;
    }
    let scratch = Scratch::new();
    shared_library(&c_compiler().expect("a host C compiler"), &scratch.0);

    let klib = scratch.0.join("shared_call.klib");
    let built = Command::new(common::krusty_binary())
        .arg("cinterop")
        .arg("-def")
        .arg(shared_fixtures().join("shared_call.def"))
        .arg("-compiler-option")
        .arg(format!("-I{}", shared_fixtures().display()))
        .arg("-linker-option")
        .arg(format!("-L{}", scratch.0.display()))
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
        "krusty cinterop builds the interop KLIB silently"
    );
    // The implementation is gone before the program is built: the KLIB's link facts are all the
    // link reads.
    let loaded = scratch.0.join("loaded");
    std::fs::create_dir_all(&loaded).expect("create the loader's library directory");
    std::fs::rename(scratch.0.join(SHARED_LIBRARY), loaded.join(SHARED_LIBRARY))
        .expect("move the shared library out of the link's reach");

    let native_inputs = krusty_native::NativeKlibInputs::open(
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
    .expect("assemble the interop KLIB and Native stdlib KLIB once");
    let libraries = native_inputs.libraries();
    for (name, expected) in [
        ("krusty_shared_sum", "krusty_shared_sum"),
        ("krusty_shared_scale", "krusty_shared_scale"),
    ] {
        let symbols =
            libraries.symbols(SymbolNamespace::Package(type_name("fixture/sharedc")), name);
        let [function] = symbols.callables.functions() else {
            panic!(
                "expected one `{name}`, found {}",
                symbols.callables.functions().len()
            );
        };
        let realization = libraries
            .external_callable(
                function
                    .callable
                    .external_identity
                    .expect("the declaration has a provider identity"),
            )
            .expect("the provider realizes its assigned identity");
        let Some(krusty::libraries::KlibDeclarationSignature::Public(signature)) =
            &realization.declaration_signature
        else {
            panic!("`{name}` has a public KLIB identity")
        };
        assert_eq!(
            signature.mask(),
            4,
            "`{name}` has a Native interop identity"
        );
        assert_eq!(
            realization
                .direct_c_function
                .as_ref()
                .expect("the provider authenticated the direct C target")
                .symbol(),
            expected
        );
    }

    let (libraries, imports) = native_inputs.into_parts();

    let inputs = [SourceInput::kotlin(SHARED_SOURCE).with_file_stem("sharedCall")];
    let stems = ["sharedCall".to_owned()];
    let mut diags = DiagSink::new();
    let backend = CraneliftBackend::new(target)
        .with_entry(Entry::Box)
        .verified();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(backend.compilation_target(), Box::new(libraries)),
        &Session::new(krusty::features::LangFeatures::from_environment(), "shared"),
        &mut diags,
    );
    let artifacts = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    assert_eq!(
        diags.render_all(
            &[("sharedCall.kt", SHARED_SOURCE)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        ""
    );
    let objects = artifacts
        .iter()
        .filter(|(name, _)| name.ends_with(".o"))
        .map(|(_, bytes)| bytes.as_slice())
        .collect::<Vec<_>>();

    assert_eq!(
        imports
            .iter()
            .map(|library| {
                let exports = library.exports().into_iter().map(|(name, _)| name);
                (library.soname(), exports.collect::<Vec<_>>())
            })
            .collect::<Vec<_>>(),
        vec![(
            SHARED_LIBRARY,
            vec![
                "krusty_shared_scale",
                "krusty_shared_sum",
                "krusty_shared_total"
            ]
        )]
    );
    let image = krusty_native::link_program_with_libraries(&objects, &imports, target)
        .expect("link the Native program with its imported library");
    let executable = scratch.0.join("program");
    std::fs::write(&executable, image).expect("write the Native program");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755))
            .expect("make the Native program executable");
    }
    let output = common::run_freshly_written(
        Command::new(&executable)
            .env_clear()
            .env("LD_LIBRARY_PATH", &loaded),
    )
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
        "the program calls both C functions through the imported shared library"
    );
}

const VARIADIC_SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import fixture.sharedc.krusty_shared_total

fun box(): String = if (krusty_shared_total(1, 1.5) == 1) \"OK\" else \"wrong\"
";

#[test]
fn a_call_of_a_variadic_c_function_with_a_floating_point_argument_declines_exactly() {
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
    if !native_sysroot_installed(target) {
        return;
    }
    let scratch = Scratch::new();
    shared_library(&c_compiler().expect("a host C compiler"), &scratch.0);
    let klib = scratch.0.join("shared_call.klib");
    let built = Command::new(common::krusty_binary())
        .arg("cinterop")
        .arg("-def")
        .arg(shared_fixtures().join("shared_call.def"))
        .arg("-compiler-option")
        .arg(format!("-I{}", shared_fixtures().display()))
        .arg("-linker-option")
        .arg(format!("-L{}", scratch.0.display()))
        .arg("-o")
        .arg(&klib)
        .output()
        .expect("run krusty cinterop");
    assert_eq!(
        (
            built.status.code(),
            String::from_utf8_lossy(&built.stderr).into_owned()
        ),
        (Some(0), String::new())
    );
    let (libraries, _imports) = krusty_native::NativeKlibInputs::open(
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
    .expect("a library declaring a variadic C function opens")
    .into_parts();

    let inputs = [SourceInput::kotlin(VARIADIC_SOURCE).with_file_stem("variadicCall")];
    let stems = ["variadicCall".to_owned()];
    let mut diags = DiagSink::new();
    let backend = CraneliftBackend::new(target)
        .with_entry(Entry::Box)
        .verified();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(backend.compilation_target(), Box::new(libraries)),
        &Session::new(
            krusty::features::LangFeatures::from_environment(),
            "variadic",
        ),
        &mut diags,
    );
    let artifacts = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    assert!(artifacts.is_empty(), "a declined file must emit no object");
    assert_eq!(diags.diags.len(), 1, "one selected call declines once");
    assert_eq!(
        diags.render_all(
            &[("variadicCall.kt", VARIADIC_SOURCE)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        "variadicCall.kt:4:25: error: krusty: the native backend does not support a floating-point variable argument of the C function `krusty_shared_total` yet\nfun box(): String = if (krusty_shared_total(1, 1.5) == 1) \"OK\" else \"wrong\"\n                        ^^^^^^^^^^^^^^^^^^^^^^^^^^^\n"
    );
}

/// Whether `krusty cinterop` can read `target`'s headers: its pinned sysroot is installed or can
/// be downloaded. Without it the test is skipped, unless `KRUSTY_REQUIRE_KOTLIN_NATIVE` demands it.
fn native_sysroot_installed(target: NativeTarget) -> bool {
    match krusty_native::cinterop::target_sysroot(target) {
        Ok(_) => true,
        Err(error) => {
            assert!(
                std::env::var_os("KRUSTY_REQUIRE_KOTLIN_NATIVE").is_none(),
                "the pinned Native sysroot is required: {error}"
            );
            false
        }
    }
}

/// `krusty cinterop` builds the stock `posix.def` header set from Kotlin/Native's own sysroot, so
/// every header it records is a sysroot header the stock library records too: none comes from the
/// build machine's own C library. The pinned sysroot is also the toolchain dependency the
/// distribution's `konan.properties` names for the target, so a Kotlin/Native release that moves
/// to another one fails here until the pin is reviewed.
#[test]
fn posix_headers_are_read_from_the_kotlin_native_sysroot() {
    let Some(target) = NativeTarget::host().filter(|target| target.arch == Arch::X86_64) else {
        return;
    };
    if !native_sysroot_installed(target) {
        return;
    }
    let release = krusty::kotlin_version::environment_release();
    let distribution = krusty::toolchain::kotlin_native_distribution_for_release(release)
        .expect("the Kotlin/Native distribution");
    let properties = std::fs::read_to_string(distribution.join("konan/konan.properties"))
        .expect("the distribution's konan.properties");
    let named = properties
        .lines()
        .find_map(|line| line.strip_prefix("toolchainDependency.linux_x64 = "))
        .expect("konan.properties names the linux_x64 toolchain dependency");
    assert_eq!(
        krusty::toolchain::native_sysroot::pinned("linux_x64")
            .expect("a pinned sysroot")
            .dependency,
        named
    );
    let scratch = Scratch::new();
    // The stock definition without its `linkerOpts`, which name glibc itself.
    let stock_def =
        std::fs::read_to_string(distribution.join("konan/platformDef/linux_x64/posix.def"))
            .expect("the stock posix.def");
    let def = scratch.0.join("posix.def");
    std::fs::write(
        &def,
        stock_def
            .lines()
            .filter(|line| !line.starts_with("linkerOpts"))
            .map(|line| format!("{line}\n"))
            .collect::<String>(),
    )
    .expect("write the definition");
    let library = scratch.0.join("posix");
    let built = Command::new(common::krusty_binary())
        .args(["cinterop", "-Xccall-mode", "direct", "-nopack", "-def"])
        .arg(&def)
        .arg("-o")
        .arg(&library)
        .output()
        .expect("run krusty cinterop");
    assert_eq!(
        (
            built.status.code(),
            String::from_utf8_lossy(&built.stdout).into_owned(),
            String::from_utf8_lossy(&built.stderr).into_owned()
        ),
        (Some(0), String::new(), String::new()),
        "krusty cinterop builds posix from the sysroot silently"
    );

    let included = |manifest: &Path| -> Vec<String> {
        let text = std::fs::read_to_string(manifest).expect("a manifest");
        text.lines()
            .find_map(|line| line.strip_prefix("includedHeaders="))
            .expect("the manifest lists its headers")
            .split(' ')
            .filter(|id| id.starts_with("usr/"))
            .map(str::to_owned)
            .collect()
    };
    let ours = included(&library.join("default/manifest"));
    let stock = included(&distribution.join(
        "klib/platform/linux_x64/org.jetbrains.kotlin.native.platform.posix/default/manifest",
    ));
    assert!(!ours.is_empty(), "posix reads headers from the sysroot");
    let foreign: Vec<_> = ours.iter().filter(|id| !stock.contains(id)).collect();
    assert_eq!(
        foreign,
        Vec::<&String>::new(),
        "every sysroot header krusty records is one the stock library records"
    );
    // The builtin-valued macros bind as the stock library binds them.
    // 2.5 renamed the tool's signature dump. Its output is a `// Declared signatures` section and
    // then a `// Imported signatures` one; the imports follow the call mode the library was built
    // in (the stock 2.5 library annotates with `CCall`, krusty's direct one with `CCall.Direct`),
    // so only the declarations are compared.
    let dump = if release >= krusty::kotlin_version::KotlinVersion::V2_5_0 {
        "dump-signatures"
    } else {
        "dump-metadata-signatures"
    };
    let signatures = |library: &Path| -> Vec<String> {
        common::klib_tool_output(dump, library)
            .lines()
            .take_while(|line| !line.starts_with("// Imported signatures"))
            .filter(|line| !line.starts_with("Picked up ") && !line.starts_with("//"))
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect()
    };
    let stock_library =
        distribution.join("klib/platform/linux_x64/org.jetbrains.kotlin.native.platform.posix");
    let our_signatures = signatures(&library);
    let missing: Vec<String> = signatures(&stock_library)
        .into_iter()
        .filter(|signature| {
            let name = signature
                .strip_prefix("platform.posix/")
                .unwrap_or(signature);
            name.starts_with("ATOMIC_")
                || ["HUGE_VAL", "HUGE_VALF", "INFINITY", "NAN"]
                    .iter()
                    .any(|macro_name| {
                        name.starts_with(&format!("{macro_name}."))
                            || name.starts_with(&format!("{macro_name}|"))
                    })
        })
        .filter(|signature| !our_signatures.contains(signature))
        .collect();
    assert_eq!(
        missing,
        Vec::<String>::new(),
        "the stock builtin macros are all bound"
    );
    assert_eq!(
        ours[..7],
        [
            "usr/include/alloca.h",
            "usr/include/features.h",
            "usr/include/stdc-predef.h",
            "usr/include/sys/cdefs.h",
            "usr/include/bits/wordsize.h",
            "usr/include/gnu/stubs.h",
            "usr/include/gnu/stubs-64.h",
        ]
    );
}

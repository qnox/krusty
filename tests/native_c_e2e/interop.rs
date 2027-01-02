//! Interop KLIB declarations selected through the Native KLIB provider and called with the C ABI.
//!
//! The first tests use a Kotlin/Native-built fixture, metadata-only, whose implementation is a
//! separate C object linked by hand. The last builds the interop KLIB with `krusty cinterop` from a
//! checked-in `.def` file and header, and links the program with the shared library that KLIB's
//! link facts name, as a program built against it links.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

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

/// Kotlin/Native's own interop library of `tests/fixtures/native_cinterop/<name>.def`, made once
/// per process by the provisioned distribution's `cinterop` (recorded under the shared reference
/// archive) and left unpacked in the scratch root. `None` without a Kotlin/Native distribution.
fn interop_library(name: &str, cell: &'static OnceLock<Option<PathBuf>>) -> Option<PathBuf> {
    cell.get_or_init(|| {
        crate::reference_recording_support::kotlin_native_root()?;
        let include = shared_fixtures();
        let out = common::scratch_dir()?.join(name);
        Some(common::kotlin_native_cinterop(
            &include.join(format!("{name}.def")),
            &include,
            &["-compiler-option", &format!("-I{}", include.display())],
            &out,
        ))
    })
    .clone()
}

/// `direct_call.def`: one scalar function and one pointer function taking a `CValuesRef`.
pub(super) fn fixture() -> Option<PathBuf> {
    static LIBRARY: OnceLock<Option<PathBuf>> = OnceLock::new();
    interop_library("direct_call", &LIBRARY)
}

/// `struct_fields.def`: a C struct with scalar, floating-point and self-pointer members.
pub(super) fn struct_fields() -> Option<PathBuf> {
    static LIBRARY: OnceLock<Option<PathBuf>> = OnceLock::new();
    interop_library("struct_fields", &LIBRARY)
}

fn libraries(target: NativeTarget) -> Option<krusty_native::NativeKlibInputs> {
    let stdlib = krusty::toolchain::kotlin_stdlib_klib(
        krusty::compilation_target::CompilationTarget::Native,
    )?;
    Some(
        krusty_native::NativeKlibInputs::open(
            &[
                krusty::klib_libraries::KlibLibraryInput::dependency(fixture()?),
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

/// Compile `source` against the direct-call fixture, link it with the fixture's C object and run
/// it: what its `box` printed, or `None` when this host cannot link a Native program.
fn run_direct_call_program(source: &str, stem: &str) -> Option<String> {
    let target = NativeTarget::host()
        .filter(|target| target.arch == Arch::X86_64 && krusty_native::can_link(*target))?;
    let Some(inputs) = libraries(target) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "required Native stdlib KLIB is unavailable"
        );
        return None;
    };

    let (libraries, imports) = inputs.into_parts();
    assert!(
        imports.is_empty(),
        "the direct-call fixture names no C libraries"
    );
    let inputs = [SourceInput::kotlin(source).with_file_stem(stem)];
    let stems = [stem.to_owned()];
    let mut diags = DiagSink::new();
    let backend = CraneliftBackend::new(target)
        .with_entry(Entry::Box)
        .verified();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(backend.compilation_target(), Box::new(libraries)),
        &Session::new(krusty::features::LangFeatures::from_environment(), stem),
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
    assert!(
        output.status.success(),
        "exit {:?}: {}{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr),
        String::from_utf8_lossy(&output.stdout)
    );
    Some(String::from_utf8(output.stdout).expect("the Native output is UTF-8"))
}

#[test]
fn an_authenticated_direct_c_pointer_crosses_a_values_ref_parameter_as_its_address() {
    let Some(stdout) = run_direct_call_program(POINTER_SOURCE, "directPointer") else {
        return;
    };
    assert_eq!(
        stdout,
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "a null and a pointer cross a `CValuesRef` parameter as their addresses"
    );
}

// PLATFORM-SPECIFIC: `kotlinx.cinterop` exists only in the Kotlin/Native stdlib.
const SCOPED_VALUES_SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import fixture.directc.krusty_fixture_pointer
import kotlinx.cinterop.ByteVar
import kotlinx.cinterop.CValuesRef
import kotlinx.cinterop.addressOf
import kotlinx.cinterop.refTo
import kotlinx.cinterop.reinterpret
import kotlinx.cinterop.usePinned

fun through(values: CValuesRef<ByteVar>?) = krusty_fixture_pointer(values)

fun box(): String {
    val bytes = ByteArray(4)
    val first = krusty_fixture_pointer(bytes.refTo(0))
    val third = krusty_fixture_pointer(bytes.refTo(2))
    if (first == null || third == null) return \"a pointer became a null\"
    if (third.rawValue.toLong() - first.rawValue.toLong() != 2L) {
        return \"elements are \" + (third.rawValue.toLong() - first.rawValue.toLong()) + \" apart\"
    }
    var element = 0L
    bytes.usePinned { element = it.addressOf(0).rawValue.toLong() }
    if (first.rawValue.toLong() != element + 1) return \"the array's own address is not what crossed\"
    val viaParameter = through(bytes.refTo(1))
    if (viaParameter == null || viaParameter.rawValue.toLong() != element + 2) {
        return \"a parameter of CValuesRef type crossed as another address\"
    }
    val viaPointer = through(first.reinterpret<ByteVar>())
    if (viaPointer == null || viaPointer.rawValue.toLong() != first.rawValue.toLong() + 1) {
        return \"a pointer held as a CValuesRef crossed as another address\"
    }
    val none = through(null)
    if (none == null || none.rawValue.toLong() != 4096L) return \"null crossed as another address\"
    return \"OK\"
}
";

#[test]
fn a_values_ref_that_is_not_a_pointer_crosses_as_the_address_its_memory_scope_gives_it() {
    let Some(stdout) = run_direct_call_program(SCOPED_VALUES_SOURCE, "scopedValues") else {
        return;
    };
    assert_eq!(
        stdout,
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "`array.refTo(i)` passes the address of the pinned element, and a `CValuesRef` value \
         passes the address `getPointer` of the call's memory scope answers (kotlinc-native's \
         `ref?.getPointer(memScope)`)"
    );
}

// PLATFORM-SPECIFIC: `kotlinx.cinterop` exists only in the Kotlin/Native stdlib.
const THROWING_VALUES_REF_SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import fixture.directc.krusty_fixture_pointer
import kotlinx.cinterop.AutofreeScope
import kotlinx.cinterop.ByteVar
import kotlinx.cinterop.CPointer
import kotlinx.cinterop.CValuesRef

var cleared = 0

class Throwing : CValuesRef<ByteVar>() {
    override fun getPointer(scope: AutofreeScope): CPointer<ByteVar> {
        scope.defer { cleared++ }
        throw IllegalStateException(\"no pointer\")
    }
}

fun box(): String {
    try {
        krusty_fixture_pointer(Throwing())
        return \"the call returned\"
    } catch (expected: IllegalStateException) {
    }
    if (cleared != 1) return \"the memory scope was cleared \" + cleared + \" times\"
    return \"OK\"
}
";

#[test]
fn the_memory_scope_of_a_values_ref_call_is_cleared_when_its_pointer_throws() {
    let Some(stdout) = run_direct_call_program(THROWING_VALUES_REF_SOURCE, "throwingValuesRef")
    else {
        return;
    };
    assert_eq!(
        stdout,
        format!("{}OK", krusty_native::BOX_RESULT_FRAME),
        "kotlinc-native clears the scope of `ref?.getPointer(memScope)` however the call ends, so \
         what the scope pinned or allocated is released when `getPointer` throws"
    );
}

const SHARED_SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import fixture.sharedc.krusty_shared_scale
import fixture.sharedc.krusty_shared_sum
import fixture.sharedc.krusty_shared_total
import fixture.sharedc.krusty_shared_mean

fun box(): String {
    if (krusty_shared_mean(3, 1.5, 2.5f, 3.5) != 2.5) return \"wrong mean\"
    if (krusty_shared_mean(10, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0) != 5.5) return \"wrong stack mean\"
    if (krusty_shared_mean(0) != 0.0) return \"wrong empty mean\"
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

double krusty_shared_scaled(double factor, int count, ...) {
    va_list values;
    va_start(values, count);
    int total = 0;
    for (int index = 0; index < count; index++) total += va_arg(values, int);
    va_end(values);
    return factor * total;
}
double krusty_shared_mean(int count, ...) {
    va_list values;
    va_start(values, count);
    double total = 0;
    for (int index = 0; index < count; index++) total += va_arg(values, double);
    va_end(values);
    return count == 0 ? 0 : total / count;
}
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
    Path::new(krusty::toolchain::checkout_root()).join("tests/fixtures/native_cinterop")
}

/// Build the C implementation of `shared_call.h` as the shared library [`SHARED_LIBRARY`] in
/// `directory`, named by that soname.
fn shared_library(compiler: &str, directory: &Path) {
    build_shared_library(compiler, directory, SHARED_LIBRARY, SHARED_IMPLEMENTATION);
}

/// Build the C `implementation` of a fixture header as the shared library named `soname` in
/// `directory`.
fn build_shared_library(compiler: &str, directory: &Path, soname: &str, implementation: &str) {
    let source = directory.join(format!("{soname}.c"));
    std::fs::write(&source, implementation).expect("write the C implementation");
    let output = Command::new(compiler)
        .args(["-std=c11", "-O0", "-shared", "-fPIC", "-I"])
        .arg(shared_fixtures())
        .arg(format!("-Wl,-soname,{soname}"))
        .arg("-o")
        .arg(directory.join(soname))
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

    // The target C library follows the program's own library, offered to the link for names
    // nothing else defines.
    assert_eq!(
        imports
            .iter()
            .map(|library| library.soname())
            .collect::<Vec<_>>(),
        [SHARED_LIBRARY, "libc.so.6", "libpthread.so.0", "libdl.so.2"]
    );
    assert_eq!(
        imports
            .iter()
            .filter(|library| library.soname() == SHARED_LIBRARY)
            .map(|library| {
                let exports = library.exports().into_iter().map(|(name, _)| name);
                (library.soname(), exports.collect::<Vec<_>>())
            })
            .collect::<Vec<_>>(),
        vec![(
            SHARED_LIBRARY,
            vec![
                "krusty_shared_mean",
                "krusty_shared_scale",
                "krusty_shared_scaled",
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

const FIXED_DOUBLE_SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import fixture.fixeddouble.krusty_fixed_double_sum

fun box(): String {
    if (krusty_fixed_double_sum(0.5, 0) != 0.5) return \"wrong empty sum\"
    if (krusty_fixed_double_sum(0.5, 3, 1.0, 2.5f, 3.0) != 7.0) return \"wrong sum\"
    if (krusty_fixed_double_sum(1.0, 9, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0) != 46.0) return \"wrong stack sum\"
    return \"OK\"
}
";

const FIXED_DOUBLE_IMPLEMENTATION: &str = "\
#include <stdarg.h>
#include \"variadic_fixed_double.h\"

double krusty_fixed_double_sum(double base, int count, ...) {
    va_list values;
    va_start(values, count);
    double total = base;
    for (int index = 0; index < count; index++) total += va_arg(values, double);
    va_end(values);
    return total;
}
";

/// A variadic C function whose fixed part holds a floating-point parameter: the vector registers it
/// uses count toward the number the call announces in `%al`, so the callee's `va_arg` reads every
/// variable `double` from the registers the call filled.
#[test]
fn a_fixed_double_before_floating_variable_arguments_is_counted_in_the_vector_registers() {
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
    let soname = "libkrusty_fixed_double.so";
    build_shared_library(
        &c_compiler().expect("a host C compiler"),
        &scratch.0,
        soname,
        FIXED_DOUBLE_IMPLEMENTATION,
    );
    let klib = scratch.0.join("variadic_fixed_double.klib");
    let built = Command::new(common::krusty_binary())
        .arg("cinterop")
        .arg("-def")
        .arg(shared_fixtures().join("variadic_fixed_double.def"))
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
    let loaded = scratch.0.join("loaded");
    std::fs::create_dir_all(&loaded).expect("create the loader's library directory");
    std::fs::rename(scratch.0.join(soname), loaded.join(soname))
        .expect("move the shared library out of the link's reach");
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
    .expect("assemble the interop KLIB and Native stdlib KLIB")
    .into_parts();
    let inputs = [SourceInput::kotlin(FIXED_DOUBLE_SOURCE).with_file_stem("fixedDouble")];
    let stems = ["fixedDouble".to_owned()];
    let mut diags = DiagSink::new();
    let backend = CraneliftBackend::new(target)
        .with_entry(Entry::Box)
        .verified();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(backend.compilation_target(), Box::new(libraries)),
        &Session::new(
            krusty::features::LangFeatures::from_environment(),
            "fixed-double",
        ),
        &mut diags,
    );
    let artifacts = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    assert_eq!(
        diags.render_all(
            &[("fixedDouble.kt", FIXED_DOUBLE_SOURCE)],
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
        )
    );
}

const VARIADIC_SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import fixture.sharedc.krusty_shared_total

fun box(): String = if (krusty_shared_total(1, *arrayOf<Any?>(1)) == 1) \"OK\" else \"wrong\"
";

#[test]
fn a_spread_into_the_variable_arguments_of_a_c_function_declines_exactly() {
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
        "variadicCall.kt:4:25: error: krusty: the native backend does not support a spread into the variable arguments of the C function `krusty_shared_total` yet\nfun box(): String = if (krusty_shared_total(1, *arrayOf<Any?>(1)) == 1) \"OK\" else \"wrong\"\n                        ^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^^\n"
    );
}

/// Whether `krusty cinterop` can read `target`'s headers: its pinned sysroot is installed or can
/// be downloaded. A failed download fails the test with the reason; nothing is skipped.
fn native_sysroot_installed(target: NativeTarget) -> bool {
    match krusty_native::cinterop::target_sysroot(target) {
        Ok(_) => true,
        Err(error) => panic!("the pinned Native sysroot is required: {error}"),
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
            .map(str::to_owned)
            .collect()
    };
    let ours = included(&library.join("default/manifest"));
    let stock = included(&distribution.join(
        "klib/platform/linux_x64/org.jetbrains.kotlin.native.platform.posix/default/manifest",
    ));
    assert!(!ours.is_empty(), "posix reads headers from the sysroot");
    // The sysroot headers by path, the clang resource headers by content hash: the same list, in
    // the same order, as the stock library records.
    assert_eq!(ours, stock, "includedHeaders");
    // 2.5 renamed the tool's signature dump. Its output is a `// Declared signatures` section and
    // then a `// Imported signatures` one; the imports follow the call mode the library was built
    // in (the stock 2.5 library annotates with `CCall`, krusty's direct one with `CCall.Direct`),
    // so only the declarations are compared.
    let dump = if release >= krusty::kotlin_version::KotlinVersion::V2_5_0 {
        "dump-signatures"
    } else {
        "dump-metadata-signatures"
    };
    let signatures = |library: &Path| -> std::collections::BTreeSet<String> {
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
    let ours = signatures(&library);
    let stock = signatures(&stock_library);
    assert_eq!(
        (
            stock.difference(&ours).cloned().collect::<Vec<_>>(),
            ours.difference(&stock).cloned().collect::<Vec<_>>()
        ),
        (Vec::<String>::new(), Vec::<String>::new()),
        "the posix library declares exactly the stock library's signatures"
    );
}

const FIXED_FLOAT_SOURCE: &str = "\
@file:OptIn(kotlinx.cinterop.ExperimentalForeignApi::class)
import fixture.sharedc.krusty_shared_scaled

fun box(): String = if (krusty_shared_scaled(1.5, 2, 20, 22) == 63.0) \"OK\" else \"wrong\"
";

/// The `%al` stub is x86-64 System V machine code. A target whose convention passes no vector
/// register count must keep an ordinary indirect call, even when a fixed parameter is a `Double`.
#[test]
fn a_fixed_floating_point_parameter_does_not_route_other_targets_through_the_x86_stub() {
    let target = NativeTarget::new(Arch::Aarch64, krusty_native::Os::Linux);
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
    let klib = scratch.0.join("shared_call.klib");
    let built = Command::new(common::krusty_binary())
        .arg("cinterop")
        .arg("-target")
        .arg(target.konan_name().expect("a Kotlin/Native target name"))
        .arg("-def")
        .arg(shared_fixtures().join("shared_call_header_only.def"))
        .arg("-compiler-option")
        .arg(format!("-I{}", shared_fixtures().display()))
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
    .expect("an aarch64 interop library opens")
    .into_parts();

    let inputs = [SourceInput::kotlin(FIXED_FLOAT_SOURCE).with_file_stem("fixedFloat")];
    let stems = ["fixedFloat".to_owned()];
    let mut diags = DiagSink::new();
    let backend = CraneliftBackend::new(target)
        .with_entry(Entry::Box)
        .verified();
    let analysis = krusty::frontend::analyze_source_set_streaming(
        &inputs,
        krusty::frontend::PlatformProvider::new(backend.compilation_target(), Box::new(libraries)),
        &Session::new(
            krusty::features::LangFeatures::from_environment(),
            "fixedfloat",
        ),
        &mut diags,
    );
    let artifacts = krusty::compiler::emit_analyzed(analysis, &stems, &backend, &mut diags);
    assert_eq!(
        diags.render_all(
            &[("fixedFloat.kt", FIXED_FLOAT_SOURCE)],
            krusty::diag::DiagnosticNames::Hidden
        ),
        ""
    );
    let objects = artifacts
        .iter()
        .filter(|(name, _)| name.ends_with(".o"))
        .collect::<Vec<_>>();
    assert!(!objects.is_empty(), "the call lowers to an object");
    let needle = b"$vector_count_";
    for (name, bytes) in objects {
        assert!(
            !bytes.windows(needle.len()).any(|window| window == needle),
            "`{name}` routes the call through the x86-64 vector-count stub"
        );
    }
}

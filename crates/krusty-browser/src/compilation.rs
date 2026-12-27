use krusty::backend::Backend;
use krusty::compiler::emit_analyzed;
use krusty::diag::DiagSink;
use krusty::features::{LangFeatures, Session};
use krusty::frontend::{analyze_source_set_streaming, PlatformProvider};
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};
use krusty::kotlin_version::KotlinVersion;
use krusty::plugins::registry::NativePlugins;
use krusty::source::SourceInput;
use krusty_wasm::WasmBackend;

use crate::{Archive, Compilation};

const MODULE: &str = "preview";
pub(super) fn open_libraries(
    stdlib: Archive,
    dependencies: Vec<Archive>,
) -> Result<KlibLibraries, krusty::klib_libraries::KlibLibrariesOpenError> {
    let stdlib = KlibLibraryInput::platform_stdlib(stdlib.name.into(), KlibStdlibSemantics::Wasm)
        .with_archive_bytes(stdlib.bytes.into());
    let inputs = std::iter::once(stdlib)
        .chain(dependencies.into_iter().map(|archive| {
            KlibLibraryInput::dependency(archive.name.into())
                .with_archive_bytes(archive.bytes.into())
        }))
        .collect::<Vec<_>>();
    let link = krusty_wasm::signature_link(
        LangFeatures::for_release_default(KotlinVersion::newest()).reference(),
    );
    KlibLibraries::open_linked(&inputs, link)
}

pub(super) fn compile(
    libraries: &KlibLibraries,
    source: &str,
) -> Result<Compilation, std::str::Utf8Error> {
    let backend = WasmBackend::for_browser();
    let platform = PlatformProvider::new(
        backend.compilation_target(),
        Box::new(libraries.for_compilation()),
    )
    .with_native_plugins(NativePlugins::compose());
    let session = Session::new(
        LangFeatures::for_release_default(KotlinVersion::newest()),
        MODULE,
    );
    let mut diagnostics = DiagSink::new();
    let analysis = analyze_source_set_streaming(
        &[SourceInput::kotlin(source).with_file_stem("Main")],
        platform,
        &session,
        &mut diagnostics,
    );
    let artifacts = emit_analyzed(analysis, &["Main".to_owned()], &backend, &mut diagnostics);
    let mut result = Compilation {
        diagnostics: diagnostics.render("Main.kt", source),
        wasm: None,
        loader: None,
    };
    if diagnostics.has_errors() {
        return Ok(result);
    }
    for (name, bytes) in artifacts {
        match name.as_str() {
            "preview.wasm" => result.wasm = Some(bytes.into_boxed_slice()),
            "preview.mjs" => result.loader = Some(std::str::from_utf8(&bytes)?.to_owned()),
            _ => {}
        }
    }
    Ok(result)
}

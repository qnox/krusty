use super::*;
use crate::backend::{Backend, CheckedIrFile};
use crate::compilation_target::CompilationTarget;
use crate::features::Session;
use crate::klib::write::{KlibPlatform, KlibStamp};
use crate::klib_writer::backend::KlibBackend;
use crate::libraries::EmptySymbolSource;
use crate::source::SourceInput;

/// Records the module of each file it lowers. One that emits dependency support lowers no file
/// until the whole program is checked.
struct RecordingTarget {
    emits_dependency_support: bool,
}

impl Backend for RecordingTarget {
    type State = Vec<String>;

    fn emits_dependency_support(&self) -> bool {
        self.emits_dependency_support
    }

    fn compilation_target(&self) -> CompilationTarget {
        CompilationTarget::Native
    }

    fn lower_ir_file(
        &self,
        file: CheckedIrFile<'_>,
        state: &mut Self::State,
        _diags: &mut DiagSink,
    ) -> Vec<Artifact> {
        for declaration in &file.ir.package_functions {
            assert!(
                file.dependency_exports
                    .callable(declaration.function)
                    .is_some(),
                "target code receives the exact KLIB identity exported for its callable"
            );
        }
        state.push(file.module_name.to_string());
        let stem = &file.stems[file.source.raw() as usize];
        vec![(
            format!("{}/{stem}.o", file.module_name),
            file.module_name.as_bytes().to_vec(),
        )]
    }

    fn finalize(&self, state: Self::State, module_name: &str) -> Vec<Artifact> {
        vec![(
            format!("{module_name}.program"),
            state.join(",").into_bytes(),
        )]
    }
}

fn analysis(
    source: &str,
    stem: &str,
    module_name: &str,
    diags: &mut DiagSink,
) -> StreamingSourceSetAnalysis {
    let inputs = [SourceInput::kotlin(source).with_file_stem(stem)];
    crate::frontend::analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::new(
            CompilationTarget::Native,
            Box::new(EmptySymbolSource),
        ),
        &Session::new(crate::features::LangFeatures::new(), module_name),
        diags,
    )
    .into()
}

fn metadata() -> KlibBackend {
    KlibBackend::new(
        KlibPlatform::Native,
        KlibStamp::new(
            crate::kotlin_version::KotlinVersion::newest(),
            crate::language_version::LanguageVersion::default(),
        ),
    )
}

fn manifest(module: &EmittedDependencyModule) -> &str {
    let bytes = module
        .artifacts()
        .iter()
        .find_map(|(path, bytes)| (path == "default/manifest").then_some(bytes))
        .expect("a KLIB sidecar carries its manifest");
    std::str::from_utf8(bytes).expect("a KLIB manifest is UTF-8")
}

#[test]
fn separately_analyzed_modules_publish_distinct_metadata_and_share_target_state() {
    emit_two_modules(&RecordingTarget {
        emits_dependency_support: false,
    });
}

#[test]
fn a_dependency_support_target_lowers_every_module_once_the_program_is_checked() {
    emit_two_modules(&RecordingTarget {
        emits_dependency_support: true,
    });
}

/// Emit a library module and an application module through one session, asserting that the
/// target lowers both in arrival order. A target that emits dependency support has lowered nothing
/// before `finish`, which closes its support over the whole program.
fn emit_two_modules(backend: &RecordingTarget) {
    let mut session = EmissionSession::new(backend);

    let mut lib_diags = DiagSink::new();
    let lib = session
        .emit_module(
            analysis(
                "package demo\nfun answer(value: Int): Int = value",
                "Lib",
                "lib",
                &mut lib_diags,
            ),
            &["Lib".to_string()],
            &metadata(),
            &mut lib_diags,
        )
        .expect("lib emits");
    assert!(lib_diags.diags.is_empty(), "{:#?}", lib_diags.diags);
    assert_eq!(lib.name(), "lib");
    assert!(manifest(&lib).contains("unique_name=lib\n"));

    let mut app_diags = DiagSink::new();
    let app = session
        .emit_module(
            analysis(
                "package demo\nfun box(): String = \"OK\"",
                "App",
                "app",
                &mut app_diags,
            ),
            &["App".to_string()],
            &metadata(),
            &mut app_diags,
        )
        .expect("app emits");
    assert!(app_diags.diags.is_empty(), "{:#?}", app_diags.diags);
    assert_eq!(app.name(), "app");
    assert!(manifest(&app).contains("unique_name=app\n"));

    let lowered = session
        .state
        .as_ref()
        .expect("an unfinished session retains its target state");
    if backend.emits_dependency_support {
        assert!(lowered.is_empty(), "lowered before finish: {lowered:?}");
    } else {
        assert_eq!(lowered, &["lib", "app"]);
    }

    let mut finish_diags = DiagSink::new();
    let target = session.finish("program", &mut finish_diags);
    assert!(finish_diags.diags.is_empty(), "{:#?}", finish_diags.diags);
    assert_eq!(
        target,
        [
            ("lib/Lib.o".to_string(), b"lib".to_vec()),
            ("app/App.o".to_string(), b"app".to_vec()),
            ("program.program".to_string(), b"lib,app".to_vec()),
        ]
    );
}

/// A platform whose dependency has a declaration that did not decode.
struct FailingDependency;

impl crate::symbol_source::SymbolSource for FailingDependency {}

impl crate::libraries::SemanticPlatform for FailingDependency {
    fn dependency_decode_failure(&self) -> Option<String> {
        Some("a dependency declaration failed to decode".to_owned())
    }
}

#[test]
fn a_session_module_reports_a_dependency_declaration_that_failed_to_decode() {
    let backend = RecordingTarget {
        emits_dependency_support: false,
    };
    let mut session = EmissionSession::new(&backend);
    let mut diags = DiagSink::new();
    let inputs =
        [SourceInput::kotlin("package demo\nfun box(): String = \"OK\"").with_file_stem("App")];
    let analysis = crate::frontend::analyze_source_set_in(
        &inputs,
        crate::frontend::PlatformProvider::new(
            CompilationTarget::Native,
            Box::new(FailingDependency),
        ),
        &Session::new(crate::features::LangFeatures::new(), "app"),
        &mut diags,
    );
    let emitted = session.emit_module(analysis, &["App".to_string()], &metadata(), &mut diags);
    assert!(emitted.is_none());
    let messages: Vec<&str> = diags.diags.iter().map(|d| d.msg.as_str()).collect();
    assert_eq!(messages, ["a dependency declaration failed to decode"]);
}

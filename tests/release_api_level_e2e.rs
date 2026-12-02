//! An e2e compile gives the JVM provider the release's API level, so a stdlib declaration with
//! `@SinceKotlin` of that release is selected, as kotlinc selects it.
use std::path::PathBuf;
use std::rc::Rc;

use krusty::compilation_target::CompilationTarget;
use krusty::diag::{line_col, DiagSink, Severity};
use krusty::features::Session;
use krusty::jvm::classpath::Classpath;
use krusty::source::SourceInput;

use krusty::kotlin_version::KotlinVersion;
use krusty::language_version::LanguageVersion;

use crate::common;

/// `ifOrNull` is `@SinceKotlin("2.5")` in the 2.5.0-RC2 stdlib.
const SOURCE: &str = "@OptIn(ExperimentalStdlibApi::class)\n\
                      fun chosen(): Int? = ifOrNull(true) { 1 }\n";

const RELEASE: KotlinVersion = KotlinVersion::V2_5_0_RC2;

fn stdlib() -> PathBuf {
    common::kotlinc_server::kotlinc_lib_for_release(&RELEASE.to_string())
        .expect("kotlinc 2.5.0-RC2 is provisioned")
        .join("kotlin-stdlib.jar")
}

/// The classes the e2e source-set compile emits for the program at the release's own API level.
fn krusty_classes() -> Option<Vec<(String, Vec<u8>)>> {
    let settings = krusty::language_settings::LanguageSettings::for_release(
        RELEASE,
        LanguageVersion::V2_5,
        None,
        &[],
    )
    .expect("release settings");
    common::source_set_compile::compile(
        &[("Main.kt", SOURCE)],
        &[stdlib()],
        Some(common::jdk_modules().as_path()),
        None,
        None,
        &settings,
    )
}

/// Every error krusty reports for the program at `api_version`, as `line:column: message` in
/// emission order.
fn krusty_errors(api_version: LanguageVersion) -> Vec<String> {
    let settings = krusty::language_settings::LanguageSettings::for_release(
        RELEASE,
        LanguageVersion::V2_5,
        Some(api_version),
        &[],
    )
    .expect("release settings");
    let cp = Rc::new(Classpath::new(vec![
        stdlib(),
        common::jdk_modules().to_path_buf(),
    ]));
    let platform = Box::new(
        krusty::jvm::jvm_libraries::JvmLibraries::new(cp)
            .expect("JVM provider initialization")
            .with_api_version(settings.api_version),
    );
    let mut diagnostics = DiagSink::new();
    let stems = ["Main".to_string()];
    let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
        &[SourceInput::kotlin(SOURCE).with_file_stem("Main")],
        common::with_native_plugins(CompilationTarget::Jvm, platform),
        &Session::from(settings.features.clone()),
        |files, symbols| krusty::jvm::prepare_module_symbols(files, &stems, symbols),
        &mut diagnostics,
    );
    let _ = krusty::compiler::check_frontend_only(analysis, &mut diagnostics);
    diagnostics
        .diags
        .iter()
        .filter(|diagnostic| diagnostic.severity == Severity::Error)
        .map(|diagnostic| {
            let (line, column) = line_col(SOURCE, diagnostic.span.lo);
            format!(
                "{line}:{column}: {}",
                diagnostic.message(krusty::diag::DiagnosticNames::Hidden)
            )
        })
        .collect()
}

/// Every error kotlinc 2.5.0-RC2 reports for the program at `api_version`, as
/// `line:column: message` in emission order.
fn kotlinc_errors(api_version: &str) -> Vec<String> {
    let work = common::scratch_dir().expect("scratch directory");
    let main = work.join("Main.kt");
    std::fs::write(&main, SOURCE).expect("write the program");
    let args = vec![
        main.to_string_lossy().into_owned(),
        "-d".to_string(),
        work.join("out").to_string_lossy().into_owned(),
        "-cp".to_string(),
        stdlib().to_string_lossy().into_owned(),
        "-language-version".to_string(),
        "2.5".to_string(),
        "-api-version".to_string(),
        api_version.to_string(),
    ];
    let (_, output) =
        common::kotlinc_server::kotlinc_compile_for_release(&RELEASE.to_string(), &args)
            .expect("kotlinc 2.5.0-RC2 runs");
    let _ = std::fs::remove_dir_all(work);
    common::reference_diagnostics::compiler_errors(&output)
        .into_iter()
        .map(|error| format!("{}:{}: {}", error.line, error.column, error.message))
        .collect()
}

#[test]
fn a_declaration_since_the_release_is_selected_at_its_own_api_level() {
    assert_eq!(kotlinc_errors("2.5"), Vec::<String>::new());
    let classes = krusty_classes().expect("krusty compiles the program as kotlinc does");
    assert_eq!(
        classes
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["MainKt", "META-INF/main.kotlin_module"]
    );
}

#[test]
fn a_declaration_newer_than_the_api_level_is_unresolved_as_in_kotlinc() {
    let reference = kotlinc_errors("2.4");
    assert_eq!(reference, ["2:22: unresolved reference 'ifOrNull'."]);
    assert_eq!(krusty_errors(LanguageVersion::V2_4), reference);
}

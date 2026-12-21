//! Located front-end diagnostics under an explicitly selected compilation target.

use std::path::{Path, PathBuf};

use super::common_core as common;
use crate::common::compiler_diagnostics_with_reference_args;

/// Complete front-end diagnostic records, in emission order, under the explicitly selected
/// target's source rules.
pub fn front_end_diagnostic_records_for(
    target: krusty::compilation_target::CompilationTarget,
    src: &str,
    cp_jars: &[PathBuf],
    jdk_modules: Option<&Path>,
) -> Vec<krusty::diag::Diagnostic> {
    front_end_diagnostic_records_with_features_for(
        target,
        src,
        cp_jars,
        jdk_modules,
        &krusty::features::LangFeatures::from_environment(),
    )
}

/// Complete front-end diagnostic records under an explicitly selected target and release-owned
/// language feature set.
pub fn front_end_diagnostic_records_with_features_for(
    target: krusty::compilation_target::CompilationTarget,
    src: &str,
    cp_jars: &[PathBuf],
    jdk_modules: Option<&Path>,
    features: &krusty::features::LangFeatures,
) -> Vec<krusty::diag::Diagnostic> {
    common::on_compiler_thread(|| {
        let cp = common::fresh_classpath(cp_jars, jdk_modules);
        let platform = Box::new(
            krusty::jvm::jvm_libraries::JvmLibraries::new(cp).expect("JVM provider initialization"),
        );
        front_end_diagnostic_records_with_provider(
            src,
            common::with_native_plugins(target, platform),
            features,
        )
    })
}

/// Complete diagnostics against the caller's explicit target and dependency declarations.
/// A target's reference compiler must be compared with equivalent library evidence; selecting
/// Native source rules alone does not turn a JVM classpath into the Native stdlib.
pub fn front_end_diagnostic_records_with_provider(
    src: &str,
    provider: krusty::frontend::PlatformProvider,
    features: &krusty::features::LangFeatures,
) -> Vec<krusty::diag::Diagnostic> {
    let inputs = [krusty::source::SourceInput::kotlin(src)];
    let mut diags = krusty::diag::DiagSink::new();
    let analysis = krusty::frontend::analyze_source_set_in_and_prepare(
        &inputs,
        provider,
        &krusty::features::Session::from(features.clone()),
        |_, _| {},
        &mut diags,
    );
    let _ = krusty::compiler::check_frontend_only(analysis, &mut diags);
    diags.diags
}

/// Front-end diagnostics rendered as `line:col: severity: message`, in emission order, under the
/// explicitly selected target's source rules.
pub fn front_end_diagnostics_located_for(
    target: krusty::compilation_target::CompilationTarget,
    src: &str,
    cp_jars: &[PathBuf],
    jdk_modules: Option<&Path>,
) -> Vec<String> {
    diagnostic_locations(
        src,
        &front_end_diagnostic_records_for(target, src, cp_jars, jdk_modules),
    )
}

/// Render every diagnostic in emission order, shared by classpath and explicit-provider callers.
pub fn diagnostic_locations(src: &str, records: &[krusty::diag::Diagnostic]) -> Vec<String> {
    records
        .iter()
        .map(|diagnostic| {
            let (line, column) = krusty::diag::line_col(src, diagnostic.span.lo);
            let severity = match diagnostic.severity {
                krusty::diag::Severity::Error => "error",
                _ => "warning",
            };
            format!(
                "{line}:{column}: {severity}: {}",
                diagnostic.message(krusty::diag::DiagnosticNames::Hidden)
            )
        })
        .collect()
}

/// Assert that krusty's errors carry kotlinc's factory names at kotlinc's positions, in kotlinc's
/// order. kotlinc's names come from its own run with `-Xrender-internal-diagnostic-names`; a krusty
/// error without a name compares as `<unnamed>`, so a message that merely reads like kotlinc's
/// cannot stand in for the factory it belongs to.
pub fn assert_error_names_match_kotlinc(src: &str) {
    let records = front_end_diagnostic_records_for(
        krusty::compilation_target::CompilationTarget::Jvm,
        src,
        &[common::stdlib_jar()],
        Some(common::jdk_modules().as_path()),
    );
    let krusty: Vec<(u32, u32, String)> = records
        .iter()
        .filter(|diagnostic| diagnostic.severity == krusty::diag::Severity::Error)
        .map(|diagnostic| {
            let (line, column) = krusty::diag::line_col(src, diagnostic.span.lo);
            let name = diagnostic
                .name
                .map_or_else(|| "<unnamed>".to_string(), |name| name.to_string());
            (line as u32, column as u32, name)
        })
        .collect();
    let reference = compiler_diagnostics_with_reference_args(
        &[("Main.kt", src)],
        &[],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
    let kotlinc: Vec<(u32, u32, String)> = reference
        .reference_stderr
        .lines()
        .filter_map(|line| {
            let rest = &line[line.find("Main.kt:")? + "Main.kt:".len()..];
            let (line_no, rest) = rest.split_once(':')?;
            let (column, rest) = rest.split_once(':')?;
            let rest = rest.strip_prefix(" error: [")?;
            let (name, _) = rest.split_once(']')?;
            Some((
                line_no.parse().ok()?,
                column.parse().ok()?,
                name.to_string(),
            ))
        })
        .collect();
    assert!(
        !kotlinc.is_empty(),
        "kotlinc reported no named error: {}",
        reference.reference_stderr
    );
    assert_eq!(
        krusty, kotlinc,
        "krusty's error names and positions against kotlinc's"
    );
}

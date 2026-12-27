//! Only a script asks the classpath whether its template exists.

use std::sync::{Arc, Mutex};

use crate::compilation_target::CompilationTarget;
use crate::diag::DiagSink;
use crate::features::{LangFeatures, Session};
use crate::frontend::{analyze_source_set_in, PlatformProvider};
use crate::libraries::{ResolvedSymbols, SemanticPlatform};
use crate::source::SourceInput;
use crate::symbol_source::{SymbolNamespace, SymbolSource};

/// Records each classifier key asked of it and publishes nothing.
#[derive(Clone, Default)]
struct RecordingSource {
    asked: Arc<Mutex<Vec<String>>>,
}

impl SymbolSource for RecordingSource {
    fn symbols(&self, namespace: SymbolNamespace, name: &str) -> std::sync::Arc<ResolvedSymbols> {
        let owner = match namespace {
            SymbolNamespace::Package(package) => package.render(),
            SymbolNamespace::Classifier(owner) => owner.render(),
        };
        self.asked
            .lock()
            .expect("the recording is not poisoned")
            .push(format!("{owner}.{name}"));
        std::sync::Arc::default()
    }
}

impl SemanticPlatform for RecordingSource {}

fn names_asked(source: SourceInput<'_>) -> Vec<String> {
    let recording = RecordingSource::default();
    let mut diagnostics = DiagSink::new();
    let _analysis = analyze_source_set_in(
        &[source],
        PlatformProvider::new(CompilationTarget::Native, Box::new(recording.clone())),
        &Session::new(LangFeatures::new(), "app"),
        &mut diagnostics,
    );
    let asked = recording
        .asked
        .lock()
        .expect("the recording is not poisoned");
    asked.clone()
}

#[test]
fn a_kotlin_source_never_asks_the_classpath_for_a_script_template() {
    let asked = names_asked(SourceInput::kotlin("fun main() {}\n").with_file_stem("Plain"));
    assert_eq!(
        asked
            .iter()
            .filter(|key| key.starts_with("kotlin/script/"))
            .count(),
        0,
        "{asked:?}"
    );
}

#[test]
fn a_script_asks_the_classpath_for_its_template() {
    let asked = names_asked(SourceInput::kotlin_script("println(1)\n").with_file_stem("Plain"));
    assert_eq!(
        asked
            .iter()
            .filter(|key| key.starts_with("kotlin/script/"))
            .count(),
        1,
        "{asked:?}"
    );
}

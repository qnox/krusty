//! Portable test programs prepared for the JVM: the placeholders a program shared with Native
//! carries (`OPTIONAL_JVM_INLINE_ANNOTATION`) expand here for the JVM and in `native_backend` for
//! Native, one rule for both.

use krusty::conformance::{prepare_test_source, TestTarget};

/// `source` with its portable placeholders expanded for the JVM.
pub fn for_jvm(source: &str) -> String {
    prepare_test_source(source, TestTarget::Jvm)
}

/// `sources` (name, text) with each text expanded for the JVM.
pub fn files_for_jvm<'a>(sources: &[(&'a str, &str)]) -> Vec<(&'a str, String)> {
    sources
        .iter()
        .map(|(name, source)| (*name, for_jvm(source)))
        .collect()
}

/// The borrowed form of [`files_for_jvm`]'s result.
pub fn borrowed<'a>(prepared: &'a [(&'a str, String)]) -> Vec<(&'a str, &'a str)> {
    prepared
        .iter()
        .map(|(name, source)| (*name, source.as_str()))
        .collect()
}

/// The text of the `// FILE: <file>` section of a shared multi-file `program`, expanded for the
/// JVM. Anything before the first marker (the program's explanatory header) belongs to no file.
pub fn program_file(program: &str, file: &str) -> String {
    let expanded = for_jvm(program);
    let mut section = String::new();
    let mut inside = false;
    for line in expanded.split_inclusive('\n') {
        if let Some(name) = line.strip_prefix("// FILE: ") {
            inside = name.trim_end() == file;
            continue;
        }
        if inside {
            section.push_str(line);
        }
    }
    assert!(!section.is_empty(), "no `// FILE: {file}` section in the program");
    section
}

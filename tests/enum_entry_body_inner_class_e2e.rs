//! A class declared in an enum entry's body is a member of the entry's class.
//!
//! `enum class A { X { inner class Inner } }` makes `A$X` a nominal class of `A`, so kotlinc lists
//! `A$X$Inner` in the `InnerClasses` table of `A$X` and of `Inner` itself, with `A$X` as its outer
//! class. The declaration name of a classifier whose owner is the entry stopped at the entry, so the
//! table had no row for it.
use super::common;

const SRC: &str = "enum class A {\n\
                   \x20   X {\n\
                   \x20       inner class Inner\n\
                   \x20       val z = Inner()\n\
                   \x20       override val test: String get() = \"OK\"\n\
                   \x20   };\n\
                   \x20   abstract val test: String\n\
                   }\n";

/// The `InnerClasses` entries of `class` as `(inner, outer, simple name, access)`, in table order.
fn inner_classes(bytes: &[u8]) -> Vec<(String, Option<String>, Option<String>, u16)> {
    krusty::jvm::classreader::parse_class(bytes)
        .expect("emitted class parses")
        .inner_classes
        .iter()
        .map(|entry| {
            (
                entry.inner.clone(),
                entry.outer.clone(),
                entry.name.clone(),
                entry.access,
            )
        })
        .collect()
}

/// Compile `SRC` with both compilers; return `(kotlinc bytes, krusty bytes)` for one class.
fn build_both(class: &str) -> Option<(Vec<u8>, Vec<u8>)> {
    let dir = common::scratch_dir()?;
    let reference_dir = dir.join("ref");
    std::fs::create_dir_all(&reference_dir).ok()?;
    let source = dir.join("EntryBodyInner.kt");
    std::fs::write(&source, SRC).ok()?;
    let (code, stderr) = common::kotlinc_compile(&[
        "-d".to_string(),
        reference_dir.to_string_lossy().into_owned(),
        "-jvm-target".to_string(),
        "25".to_string(),
        source.to_string_lossy().into_owned(),
    ])?;
    assert_eq!(code, 0, "kotlinc failed: {stderr}");
    let reference = std::fs::read(reference_dir.join(format!("{class}.class"))).ok()?;
    let classes = common::compile_in_process_metadata_cp_module_target(
        SRC,
        "EntryBodyInner",
        &[],
        "main",
        Some(69),
    )
    .expect("krusty compiles the fixture");
    let (_, krusty) = classes
        .iter()
        .find(|(name, _)| name == class)
        .unwrap_or_else(|| panic!("krusty did not emit {class}"));
    let krusty = krusty.clone();
    let _ = std::fs::remove_dir_all(&dir);
    Some((reference, krusty))
}

#[test]
fn a_classifier_in_an_enum_entry_body_has_an_inner_classes_row() {
    for class in ["A$X", "A$X$Inner"] {
        let Some((reference, krusty)) = build_both(class) else {
            eprintln!("skipping: reference kotlinc unavailable");
            return;
        };
        let want = inner_classes(&reference);
        assert!(
            want.iter().any(|(inner, ..)| inner == "A$X$Inner"),
            "reference must carry the member row — the rule under test: {want:?}"
        );
        assert_eq!(
            inner_classes(&krusty),
            want,
            "InnerClasses entries of {class}"
        );
    }
}

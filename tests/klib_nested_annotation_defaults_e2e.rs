//! PLATFORM-SPECIFIC: reads the serialized IR of a library built by kotlinc-native.
//!
//! An annotation member whose default constructs another annotation serializes that default as a
//! constructor call. The published constructor closes it over the nested annotation class: its
//! member types, the arguments the call writes, and the declaration defaults of the members it
//! omits, as a module annotation's default does.

use crate::common;
use krusty::klib_libraries::{KlibLibraries, KlibLibraryInput, KlibStdlibSemantics};
use krusty::libraries::DefaultValue;
use krusty::symbol_source::SymbolSource;
use krusty::types::{type_name, Ty, TypeName};

const LIBRARY: &str = "package lib

annotation class Inner(val label: String = \"K\", val weight: Int = 1)

annotation class Middle(val inner: Inner = Inner(weight = 2))

annotation class Outer(val middle: Middle = Middle(Inner(\"O\")), val inner: Inner = Inner())
";

fn constructor_defaults(libraries: &KlibLibraries, class: &str) -> Vec<Option<DefaultValue>> {
    let classifier = libraries
        .classifier(type_name(&format!("lib/{class}")))
        .expect("the annotation class is published");
    classifier.constructors[0].default_values.clone()
}

/// The annotation default, with each member's value: the one the construction writes, else its
/// declaration's default.
fn annotation(value: &Option<DefaultValue>) -> (TypeName, &[(String, Ty)], Vec<DefaultValue>) {
    let Some(DefaultValue::Annotation {
        classifier,
        members,
        values,
        defaults,
        ..
    }) = value
    else {
        panic!("expected a closed annotation default, got {value:?}");
    };
    let values = values
        .iter()
        .zip(defaults)
        .map(|(value, default)| {
            value
                .clone()
                .or_else(|| default.clone())
                .expect("an omitted member has its declaration's default")
        })
        .collect();
    (*classifier, members, values)
}

#[test]
fn a_nested_annotation_default_closes_over_its_class_from_a_kotlinc_library() {
    let Some(root) = std::env::var_os("KRUSTY_KOTLIN_NATIVE").map(std::path::PathBuf::from) else {
        assert!(
            std::env::var_os("KRUSTY_REQUIRE_KLIB").is_none(),
            "Native distribution required"
        );
        return;
    };
    let work = common::scratch_dir().expect("allocate library directory");
    let source = work.join("lib.kt");
    std::fs::write(&source, LIBRARY).unwrap();
    let library = work.join("fixture");
    common::kotlinc_native_library(&[&source], &[], &library);
    let libraries = KlibLibraries::open(&[
        KlibLibraryInput::platform_stdlib(
            root.join("klib/common/stdlib"),
            KlibStdlibSemantics::Native,
        ),
        KlibLibraryInput::dependency(library),
    ])
    .expect("read the library's declarations");

    let middle = constructor_defaults(&libraries, "Middle");
    let (class, members, values) = annotation(&middle[0]);
    assert_eq!(class, type_name("lib/Inner"));
    assert_eq!(
        members
            .iter()
            .map(|(name, _)| name.as_str())
            .collect::<Vec<_>>(),
        ["label", "weight"]
    );
    assert_eq!(
        values,
        [DefaultValue::Str("K".into()), DefaultValue::Int(2)]
    );

    let outer = constructor_defaults(&libraries, "Outer");
    let (class, _, values) = annotation(&outer[0]);
    assert_eq!(class, type_name("lib/Middle"));
    let nested = Some(values[0].clone());
    let (class, _, inner) = annotation(&nested);
    assert_eq!(class, type_name("lib/Inner"));
    assert_eq!(inner, [DefaultValue::Str("O".into()), DefaultValue::Int(1)]);
    let (_, _, values) = annotation(&outer[1]);
    assert_eq!(
        values,
        [DefaultValue::Str("K".into()), DefaultValue::Int(1)]
    );
    std::fs::remove_dir_all(work).unwrap();
}

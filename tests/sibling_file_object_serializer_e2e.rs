//! `@Serializable(with = X::class)` where `X` is an `object` another file of the module declares.
//!
//! kotlinc's generated `serializer()` returns `X.INSTANCE`. krusty read the object's kind from its
//! own file's classes only, so a sibling file's object was taken for a serializer class and built
//! with `new X(KClass)`, a constructor an object does not have. The program is the shared
//! portable regression `tests/box_regressions/serialization/siblingFileObjectSerializer.kt`; this
//! guard runs it against kotlinc on the JVM.

use super::serialization_test_support::both_compilers_box_files;

const PORTABLE_REGRESSION: &str =
    include_str!("box_regressions/serialization/siblingFileObjectSerializer.kt");

#[test]
fn a_sibling_file_object_serializer_is_its_singleton() {
    let modules = krusty::conformance::source_modules(PORTABLE_REGRESSION)
        .expect("siblingFileObjectSerializer.kt declares its files");
    let [module] = modules.as_slice() else {
        panic!("expected one module");
    };
    let names = module
        .files
        .iter()
        .map(|(name, _)| format!("{name}.kt"))
        .collect::<Vec<_>>();
    let sources = names
        .iter()
        .zip(&module.files)
        .map(|(name, (_, source))| (name.as_str(), source.as_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        both_compilers_box_files(&sources, "sibling_object_serializer"),
        "OK"
    );
}

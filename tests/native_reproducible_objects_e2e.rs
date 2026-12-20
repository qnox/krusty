//! A Native compilation of the same sources emits the same objects every time: nothing in an
//! object's layout follows the iteration order of a hashed collection.

use crate::common;

// PLATFORM-SPECIFIC: the bytes of Native objects. The program is the shared regression
// `constructorDefaultsAcrossFiles`, whose second file answers the first through several entries:
// its constructors and their defaults.
#[test]
fn a_module_compiles_to_the_same_native_objects_every_time() {
    use common::native_backend::NativeBox;

    let source = include_str!("box_regressions/constructorDefaultsAcrossFiles.kt");
    let (kotlin, java) = krusty::conformance::split_files(source).expect("split");
    assert!(java.is_empty());
    let sources: Vec<(&str, &str)> = kotlin
        .iter()
        .map(|(name, text)| (name.as_str(), text.as_str()))
        .collect();
    let Some(target) = krusty_native::NativeTarget::host() else {
        return;
    };
    let compile = || match common::native_objects(&sources, target, None) {
        Ok(objects) => Some(objects),
        Err(NativeBox::Unavailable) => None,
        Err(NativeBox::Declined(reason) | NativeBox::Failed(reason)) => panic!("{reason}"),
        Err(_) => panic!("object emission must not execute the program"),
    };
    let Some(first) = compile() else {
        return;
    };
    // One object per file, then the unit of the library functions the runtime calls
    // (`@ExportForCppRuntime`), which every program carries.
    assert_eq!(
        first.len(),
        sources.len() + 1,
        "one object per file and the runtime exports"
    );
    // Hashed collections are keyed afresh for each one, so an order that leaks shows within a
    // few compilations.
    for attempt in 1..16 {
        let again = compile().expect("the Native stdlib opened once already");
        assert_eq!(again.len(), first.len(), "compilation {attempt}");
        for (index, (object, expected)) in again.iter().zip(&first).enumerate() {
            assert!(
                object == expected,
                "the object of {} differs in compilation {attempt}",
                sources[index].0
            );
        }
    }
}

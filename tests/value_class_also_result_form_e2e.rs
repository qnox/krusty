//! The receiver `also` hands to its block and the one it returns are converted separately, so a
//! value class reaches each consumer in the form it needs. Classes are compared byte for byte with
//! kotlinc's.

use super::common;

const SOURCE: &str = include_str!("box_regressions/valueClassAlsoResultKeepsItsForm.kt");

#[test]
fn an_also_result_takes_its_consumers_form_like_kotlinc() {
    common::assert_classes_identical_to_kotlinc(
        "ValueClassAlsoResultForm",
        &SOURCE.replace("OPTIONAL_JVM_INLINE_ANNOTATION", "@JvmInline"),
        &["ValueClassAlsoResultFormKt", "Count", "Held"],
    );
}

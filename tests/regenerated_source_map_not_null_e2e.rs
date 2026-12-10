//! An inline function that returns an anonymous object, called from another inline function whose
//! lambda reads that function's own inline parameter, is expanded into a copy of the object at each
//! call. The copy names the enclosing inline function's type parameter in its generic signature,
//! keeps the receiver local the spliced lambda declares, and closes the spliced lambda with a
//! single `nop`, class file for class file as kotlinc writes it.
//!
//! The portable program is `box_regressions/regeneratedSourceMapNotNull.kt`; this leaf compares the
//! JVM class files, which the box lanes do not.

use super::common;

const SOURCE: &str = include_str!("box_regressions/regeneratedSourceMapNotNull.kt");

#[test]
fn a_regenerated_source_copy_matches_kotlinc_class_for_class() {
    common::assert_classes_identical_to_kotlinc(
        "RegeneratedSourceMapNotNull",
        SOURCE,
        &[
            "RegeneratedSourceMapNotNullKt",
            "RegeneratedSourceMapNotNullKt$blocks$$inlined$mapNotNull$1",
            "RegeneratedSourceMapNotNullKt$blocks$$inlined$mapNotNull$1$1",
            "RegeneratedSourceMapNotNullKt$mapNotNull$$inlined$source$1",
            "RegeneratedSourceMapNotNullKt$mapNotNull$1$1",
            "RegeneratedSourceMapNotNullKt$source$1",
            "RegeneratedSourceMapNotNullKt$sourceOf$$inlined$source$1",
            "RegeneratedSourceMapNotNullKt$toList$1",
        ],
    );
}

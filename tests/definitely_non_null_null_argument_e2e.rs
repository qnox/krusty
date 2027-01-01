//! `null` passed for a `T & Any` parameter whose variable another argument fixes.

use super::common;

#[test]
fn a_null_beside_other_evidence_is_checked_against_the_inferred_type() {
    let sources = [(
        "Null.kt",
        r#"fun <T> pick(x: T, y: T & Any): T & Any = x ?: y

fun use() {
    pick("", null).length
    pick(null, "").length
}
"#,
    )];
    let reference_args = common::language_directives::kotlinc_args(sources[0].1);
    assert_eq!(
        common::reference_error_blocks(&sources, &reference_args),
        ["Null.kt:4:14: null cannot be a value of a non-null type 'String'."]
    );
    common::assert_error_blocks_match_kotlinc(&sources, &reference_args);
}

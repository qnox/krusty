//! A receiver that is itself an `Iterable<T>` makes both `minus(element: T)` (with `T` inferred as
//! the iterable) and `minus(elements: Iterable<T>)` applicable; the most specific candidate wins.

use super::common;

#[test]
fn an_iterable_element_type_prefers_the_iterable_overload() {
    const SRC: &str = include_str!("box_regressions/iterableElementOverloadSpecificity.kt");
    let result = common::compiler_diagnostics(&[("Main.kt", SRC)], &[]);
    assert_eq!(
        (result.reference_code, result.reference_stderr.as_str()),
        (0, ""),
        "kotlinc rejected the fixture"
    );
    assert_eq!(
        (result.krusty_code, result.krusty_stderr.as_str()),
        (0, ""),
        "krusty rejected the fixture"
    );
    assert_eq!(common::kotlinc_box_result(SRC), "OK");
    common::expect_box_ok_with_stdlib(SRC, "IterableElementOverloadSpecificity");
}

#[test]
fn an_inapplicable_more_specific_extension_does_not_eliminate_an_applicable_one() {
    const SRC: &str = include_str!("box_regressions/iterableElementInapplicableOverload.kt");
    common::expect_box_same_as_kotlinc(SRC, "IterableElementInapplicableOverload");
}

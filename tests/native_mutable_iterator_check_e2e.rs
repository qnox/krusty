//! `is MutableIterator` and `is MutableListIterator` on Native.
//!
//! Each mapped iterator interface has a runtime marker of its own, so an object that is only an
//! `Iterator` or a `ListIterator` is not a mutable one, and the runtime's mutable iterators are.
//! The program is run by kotlinc and by krusty's JVM backend first, so Native answers kotlinc's
//! value.

use super::common::{expect_box_ok_with_stdlib, expect_native_box, kotlinc_box_result};

const SOURCE: &str = include_str!("box_regressions/mutableIteratorInstanceCheck.kt");

#[test]
fn a_mutable_iterator_is_told_from_a_read_only_one() {
    assert_eq!(
        kotlinc_box_result(SOURCE),
        "OK",
        "unexpected kotlinc result"
    );
    expect_box_ok_with_stdlib(SOURCE, "MutableIteratorInstanceCheck");
    expect_native_box(SOURCE, "MutableIteratorInstanceCheck", "OK");
}

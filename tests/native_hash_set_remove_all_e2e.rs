//! `removeAll` and `retainAll` on a `HashSet`, and on a map's key and value views, on Native.
//!
//! The program is run by kotlinc and by krusty's JVM backend first, so Native answers kotlinc's
//! value.

use super::common::{expect_box_ok_with_stdlib, expect_native_box, kotlinc_box_result};

const SOURCE: &str = include_str!("box_regressions/hashSetRemoveAllRetainAll.kt");

#[test]
fn hash_set_drops_and_retains_by_a_collection() {
    assert_eq!(
        kotlinc_box_result(SOURCE),
        "OK",
        "unexpected kotlinc result"
    );
    expect_box_ok_with_stdlib(SOURCE, "HashSetRemoveAllRetainAll");
    expect_native_box(SOURCE, "HashSetRemoveAllRetainAll", "OK");
}

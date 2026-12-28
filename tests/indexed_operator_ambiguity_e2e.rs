//! Two equally specific `get` or `set` operators for one subscript are `OVERLOAD_RESOLUTION_AMBIGUITY`,
//! listing the tied candidates as kotlinc renders them. Every program goes through kotlinc and the
//! complete reports are compared.

use super::common;

fn assert_matches_kotlinc(source: &str) {
    common::assert_error_blocks_match_kotlinc(
        &[("Main.kt", source)],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

#[test]
fn tied_member_get_operators_are_ambiguous() {
    assert_matches_kotlinc(
        "class O {\n\
         \x20   operator fun get(i: Int, j: Any) = 1\n\
         \x20   operator fun get(i: Any, j: Int) = 2\n\
         }\n\
         fun use(o: O) {\n\
         \x20   o[1, 1]\n\
         }\n",
    );
}

#[test]
fn tied_member_set_operators_are_ambiguous() {
    assert_matches_kotlinc(
        "class O {\n\
         \x20   operator fun set(i: Int, j: Any, v: Int) {}\n\
         \x20   operator fun set(i: Any, j: Int, v: Int) {}\n\
         }\n\
         fun use(o: O) {\n\
         \x20   o[1, 1] = 2\n\
         }\n",
    );
}

#[test]
fn tied_extension_get_operators_are_ambiguous() {
    assert_matches_kotlinc(
        "class O\n\
         operator fun O.get(i: Int, j: Any) = 1\n\
         operator fun O.get(i: Any, j: Int) = 2\n\
         fun use(o: O) {\n\
         \x20   o[1, 1]\n\
         }\n",
    );
}

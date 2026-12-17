//! kotlinc's `TYPE_CANT_BE_USED_FOR_CONST_VAL`: a `const val` is a primitive, an unsigned integer or
//! `String`, and the error covers the declaration from its first modifier.

use super::common;

#[test]
fn a_const_val_of_another_type_is_rejected_where_kotlinc_does() {
    let source = "const val A: Any = 1
const val B: Int? = 1
const val C: List<Int> = listOf()
const val D: Array<Int> = arrayOf()
const val E: UInt = 1u
const val F: String? = null

class Holder {
    companion object {
        private const val G: Any = 1
    }
}
";
    common::assert_named_error_blocks_match_kotlinc(&[("ConstTypes.kt", source)]);
}

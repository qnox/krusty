//! A property inherited from supertypes that do not override one another has the narrowest of
//! their types, whichever supertype is listed first.

use super::common;

const WIDE_FIRST: &str = "\
interface Narrow { val value: String }
interface Wide { val value: Any }
abstract class Flip : Wide, Narrow
class F : Flip() { override val value = \"de\" }

fun member(c: Flip) = c.value.length
fun implicit(c: Flip) = with(c) { value.length }
fun Flip.extension() = value.length

fun box(): String {
    val f = F()
    val result = \"${member(f)} ${implicit(f)} ${f.extension()}\"
    return if (result == \"2 2 2\") \"OK\" else result
}
";

const VAL_AND_VAR: &str = "\
interface Read { val cell: CharSequence }
interface Write { var cell: String }
abstract class Cell : Read, Write
class C : Cell() { override var cell = \"x\" }

fun box(): String {
    val c: Cell = C()
    c.cell = \"four\"
    with(c) { cell += \"!\" }
    return if (c.cell.length == 5) \"OK\" else c.cell
}
";

#[test]
fn a_narrower_property_of_a_later_supertype_is_read() {
    common::expect_box_ok_with_stdlib(WIDE_FIRST, "InheritedNarrowPropertyListedLast");
}

#[test]
fn an_inherited_val_and_var_of_one_name_is_writable() {
    common::expect_box_ok_with_stdlib(VAL_AND_VAR, "InheritedValAndVar");
}

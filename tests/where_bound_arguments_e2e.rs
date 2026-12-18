//! A type variable is a subtype of every one of its upper bounds, including those a `where` clause
//! adds after the first: it is an argument for a parameter of any of them, through another type
//! variable's bounds too, and selects an operator such as `contains` the same way.

use super::common;

#[test]
fn a_type_variable_is_an_argument_for_any_of_its_bounds() {
    let src = r#"fun takeCs(c: CharSequence) = c.length
fun takeU(u: UInt) = u.toInt()
fun <T> second(a: T) where T : Comparable<T>, T : CharSequence = takeCs(a)
fun <T : X, X> chained(a: T) where X : Comparable<X>, X : CharSequence = takeCs(a)
fun <T : X, X : Comparable<UInt>> unsigned(a: T) where X : UInt = takeU(a)
fun <T : X, X : Comparable<UInt>> contained(a: T): Boolean where X : UInt = (1U..10U).contains(a)
fun <T : X, X : Comparable<Int>> member(a: T): Boolean where X : Int = a in 1..10

fun box(): String {
    val results = listOf(second("ab"), chained("abc"), unsigned(4U))
    if (results != listOf(2, 3, 4)) return "$results"
    if (!contained(3U) || contained(11U)) return "contains"
    if (!member(3) || member(0)) return "in"
    return "OK"
}
"#;
    common::expect_box_same_as_kotlinc(src, "where_bound_arguments");
}

#[test]
fn a_reordered_bound_is_recarried_inside_another_parameters_class_bound() {
    let src = r#"interface Marker
open class Box<T>(val value: T)
class IntBox : Box<Int>(41), Marker

fun <X, T> take(box: T): X
    where X : Comparable<Int>, X : Int, T : Marker, T : Box<X> = box.value

fun box(): String = if (take<Int, IntBox>(IntBox()) == 41) "OK" else "nested bound"
"#;
    common::expect_box_same_as_kotlinc(src, "where_bound_nested_recarry");
}

/// A property's `where` clause precedes its initializer or delegate, as the grammar orders
/// `typeConstraints` before `= expression` / `by expression`.
#[test]
fn an_extension_property_where_clause_precedes_its_delegate() {
    let source = "import kotlin.properties.ReadOnlyProperty\n\
         \n\
         interface Named { val name: String }\n\
         interface Sized { val size: Int }\n\
         class Both : Named, Sized { override val name = \"O\"; override val size = 1 }\n\
         \n\
         fun <T> label(): ReadOnlyProperty<T, String> where T : Named, T : Sized =\n\
         \x20   ReadOnlyProperty { thisRef, _ -> thisRef.name + \"K\".repeat(thisRef.size) }\n\
         \n\
         val <T> T.label: String where T : Named, T : Sized by label()\n\
         \n\
         fun box(): String = Both().label\n";
    common::expect_box_ok_with_stdlib(source, "WhereDelegate");
    let classes = common::classes_against_kotlinc_module(&[("WhereDelegate.kt", source)]);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}

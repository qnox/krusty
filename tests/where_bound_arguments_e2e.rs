//! A type variable is a subtype of every one of its upper bounds, including those a `where` clause
//! adds after the first: it is an argument for a parameter of any of them, through another type
//! variable's bounds too, and selects an operator such as `contains` the same way.

use super::common;

#[test]
fn a_reordered_bound_is_recarried_inside_another_parameters_class_bound() {
    common::expect_box_same_as_kotlinc(
        include_str!(
            "box_regressions/aReorderedBoundIsRecarriedInsideAnotherParametersClassBound.kt"
        ),
        "where_bound_nested_recarry",
    );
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

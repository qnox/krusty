//! A modifier a declaration cannot carry is `WRONG_MODIFIER_TARGET`, and one its container rejects is
//! `WRONG_MODIFIER_CONTAINING_DECLARATION`. Each test writes every modifier that kotlinc rejects
//! for one kind of declaration, one declaration per modifier, and compares krusty's complete
//! errors (name, message, position, order) with kotlinc's. The table behind the rule is the same
//! in kotlinc 2.4.21 and 2.5.0, so every test runs on whichever release is selected.
//!
//! `external` and `expect` are not written: the platform and multiplatform checkers report them
//! too, and kotlinc adds errors of theirs that krusty does not yet produce.

use super::common;

fn assert_matches_kotlinc(source: &str) {
    common::assert_named_error_blocks_match_kotlinc(&[("test.kt", source)]);
}

#[test]
fn modifiers_rejected_on_a_enum_class_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"protected enum class E0 { A }
open enum class E1 { A }
abstract enum class E2 { A }
sealed enum class E3 { A }
inline enum class E4 { A }
noinline enum class E5 { A }
crossinline enum class E6 { A }
operator enum class E7 { A }
override enum class E8 { A }
suspend enum class E9 { A }
tailrec enum class E10 { A }
lateinit enum class E11 { A }
infix enum class E12 { A }
reified enum class E13 { A }
vararg enum class E14 { A }
const enum class E15 { A }
value enum class E16 { A }
inner enum class E17 { A }
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_annotation_class_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"protected annotation class A0
open annotation class A1
final annotation class A2
abstract annotation class A3
sealed annotation class A4
inline annotation class A5
noinline annotation class A6
crossinline annotation class A7
operator annotation class A8
override annotation class A9
suspend annotation class A10
tailrec annotation class A11
lateinit annotation class A12
infix annotation class A13
reified annotation class A14
vararg annotation class A15
const annotation class A16
value annotation class A17
inner annotation class A18
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_companion_object_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"class H0 {
open companion object
}
class H1 {
abstract companion object
}
class H2 {
sealed companion object
}
class H3 {
inline companion object
}
class H4 {
noinline companion object
}
class H5 {
crossinline companion object
}
class H6 {
operator companion object
}
class H7 {
override companion object
}
class H8 {
suspend companion object
}
class H9 {
tailrec companion object
}
class H10 {
lateinit companion object
}
class H11 {
infix companion object
}
class H12 {
reified companion object
}
class H13 {
vararg companion object
}
class H14 {
const companion object
}
class H15 {
inner companion object
}
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_interface_function_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"interface H0 {
internal fun f0()
}
interface H1 {
protected fun f1()
}
interface H2 {
final fun f2()
}
interface H3 {
sealed fun f3()
}
interface H4 {
noinline fun f4()
}
interface H5 {
crossinline fun f5()
}
interface H6 {
lateinit fun f6()
}
interface H7 {
reified fun f7()
}
interface H8 {
vararg fun f8()
}
interface H9 {
const fun f9()
}
interface H10 {
value fun f10()
}
interface H11 {
inner fun f11()
}
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_interface_property_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"interface H0 {
internal val p0: Int
}
interface H1 {
protected val p1: Int
}
interface H2 {
final val p2: Int
}
interface H3 {
sealed val p3: Int
}
interface H4 {
noinline val p4: Int
}
interface H5 {
crossinline val p5: Int
}
interface H6 {
operator val p6: Int
}
interface H7 {
suspend val p7: Int
}
interface H8 {
tailrec val p8: Int
}
interface H9 {
infix val p9: Int
}
interface H10 {
reified val p10: Int
}
interface H11 {
vararg val p11: Int
}
interface H12 {
value val p12: Int
}
interface H13 {
inner val p13: Int
}
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_secondary_constructor_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"class H0() {
open constructor(x: Int) : this()
}
class H1() {
final constructor(x: Int) : this()
}
class H2() {
abstract constructor(x: Int) : this()
}
class H3() {
sealed constructor(x: Int) : this()
}
class H4() {
inline constructor(x: Int) : this()
}
class H5() {
noinline constructor(x: Int) : this()
}
class H6() {
crossinline constructor(x: Int) : this()
}
class H7() {
operator constructor(x: Int) : this()
}
class H8() {
override constructor(x: Int) : this()
}
class H9() {
suspend constructor(x: Int) : this()
}
class H10() {
tailrec constructor(x: Int) : this()
}
class H11() {
lateinit constructor(x: Int) : this()
}
class H12() {
infix constructor(x: Int) : this()
}
class H13() {
reified constructor(x: Int) : this()
}
class H14() {
vararg constructor(x: Int) : this()
}
class H15() {
const constructor(x: Int) : this()
}
class H16() {
value constructor(x: Int) : this()
}
class H17() {
inner constructor(x: Int) : this()
}
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_enum_entry_function_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"enum class E0 { A {
protected fun f0() {}
} }
enum class E1 { A {
sealed fun f1() {}
} }
enum class E2 { A {
noinline fun f2() {}
} }
enum class E3 { A {
crossinline fun f3() {}
} }
enum class E4 { A {
lateinit fun f4() {}
} }
enum class E5 { A {
reified fun f5() {}
} }
enum class E6 { A {
vararg fun f6() {}
} }
enum class E7 { A {
const fun f7() {}
} }
enum class E8 { A {
value fun f8() {}
} }
enum class E9 { A {
inner fun f9() {}
} }
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_class_nested_in_object_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"object H0 {
protected class C0
}
object H1 {
noinline class C1
}
object H2 {
crossinline class C2
}
object H3 {
operator class C3
}
object H4 {
override class C4
}
object H5 {
suspend class C5
}
object H6 {
tailrec class C6
}
object H7 {
lateinit class C7
}
object H8 {
infix class C8
}
object H9 {
reified class C9
}
object H10 {
vararg class C10
}
object H11 {
const class C11
}
object H12 {
inner class C12
}
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_top_level_delegated_property_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"protected val p0 by lazy { 1 }
open val p1 by lazy { 1 }
final val p2 by lazy { 1 }
abstract val p3 by lazy { 1 }
sealed val p4 by lazy { 1 }
noinline val p5 by lazy { 1 }
crossinline val p6 by lazy { 1 }
operator val p7 by lazy { 1 }
override val p8 by lazy { 1 }
suspend val p9 by lazy { 1 }
tailrec val p10 by lazy { 1 }
infix val p11 by lazy { 1 }
reified val p12 by lazy { 1 }
vararg val p13 by lazy { 1 }
value val p14 by lazy { 1 }
inner val p15 by lazy { 1 }
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_member_delegated_property_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"class H0 {
sealed val p0 by lazy { 1 }
}
class H1 {
noinline val p1 by lazy { 1 }
}
class H2 {
crossinline val p2 by lazy { 1 }
}
class H3 {
operator val p3 by lazy { 1 }
}
class H4 {
suspend val p4 by lazy { 1 }
}
class H5 {
tailrec val p5 by lazy { 1 }
}
class H6 {
infix val p6 by lazy { 1 }
}
class H7 {
reified val p7 by lazy { 1 }
}
class H8 {
vararg val p8 by lazy { 1 }
}
class H9 {
value val p9 by lazy { 1 }
}
class H10 {
inner val p10 by lazy { 1 }
}
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_top_level_property_without_backing_field_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"protected val p0: Int get() = 1
open val p1: Int get() = 1
final val p2: Int get() = 1
abstract val p3: Int get() = 1
sealed val p4: Int get() = 1
noinline val p5: Int get() = 1
crossinline val p6: Int get() = 1
operator val p7: Int get() = 1
override val p8: Int get() = 1
suspend val p9: Int get() = 1
tailrec val p10: Int get() = 1
infix val p11: Int get() = 1
reified val p12: Int get() = 1
vararg val p13: Int get() = 1
value val p14: Int get() = 1
inner val p15: Int get() = 1
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_member_property_without_backing_field_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"class H0 {
sealed val p0: Int get() = 1
}
class H1 {
noinline val p1: Int get() = 1
}
class H2 {
crossinline val p2: Int get() = 1
}
class H3 {
operator val p3: Int get() = 1
}
class H4 {
suspend val p4: Int get() = 1
}
class H5 {
tailrec val p5: Int get() = 1
}
class H6 {
infix val p6: Int get() = 1
}
class H7 {
reified val p7: Int get() = 1
}
class H8 {
vararg val p8: Int get() = 1
}
class H9 {
value val p9: Int get() = 1
}
class H10 {
inner val p10: Int get() = 1
}
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_nested_object_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"class H0 {
open object O0
}
class H1 {
abstract object O1
}
class H2 {
sealed object O2
}
class H3 {
noinline object O3
}
class H4 {
crossinline object O4
}
class H5 {
operator object O5
}
class H6 {
override object O6
}
class H7 {
suspend object O7
}
class H8 {
tailrec object O8
}
class H9 {
lateinit object O9
}
class H10 {
infix object O10
}
class H11 {
reified object O11
}
class H12 {
vararg object O12
}
class H13 {
const object O13
}
class H14 {
inner object O14
}
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_nested_interface_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"class H0 {
final interface I0
}
class H1 {
noinline interface I1
}
class H2 {
crossinline interface I2
}
class H3 {
operator interface I3
}
class H4 {
override interface I4
}
class H5 {
suspend interface I5
}
class H6 {
tailrec interface I6
}
class H7 {
lateinit interface I7
}
class H8 {
infix interface I8
}
class H9 {
reified interface I9
}
class H10 {
vararg interface I10
}
class H11 {
const interface I11
}
class H12 {
inner interface I12
}
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_nested_enum_class_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"class H0 {
open enum class E0 { A }
}
class H1 {
abstract enum class E1 { A }
}
class H2 {
sealed enum class E2 { A }
}
class H3 {
inline enum class E3 { A }
}
class H4 {
noinline enum class E4 { A }
}
class H5 {
crossinline enum class E5 { A }
}
class H6 {
operator enum class E6 { A }
}
class H7 {
override enum class E7 { A }
}
class H8 {
suspend enum class E8 { A }
}
class H9 {
tailrec enum class E9 { A }
}
class H10 {
lateinit enum class E10 { A }
}
class H11 {
infix enum class E11 { A }
}
class H12 {
reified enum class E12 { A }
}
class H13 {
vararg enum class E13 { A }
}
class H14 {
const enum class E14 { A }
}
class H15 {
value enum class E15 { A }
}
class H16 {
inner enum class E16 { A }
}
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_nested_annotation_class_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"class H0 {
open annotation class A0
}
class H1 {
final annotation class A1
}
class H2 {
abstract annotation class A2
}
class H3 {
sealed annotation class A3
}
class H4 {
inline annotation class A4
}
class H5 {
noinline annotation class A5
}
class H6 {
crossinline annotation class A6
}
class H7 {
operator annotation class A7
}
class H8 {
override annotation class A8
}
class H9 {
suspend annotation class A9
}
class H10 {
tailrec annotation class A10
}
class H11 {
lateinit annotation class A11
}
class H12 {
infix annotation class A12
}
class H13 {
reified annotation class A13
}
class H14 {
vararg annotation class A14
}
class H15 {
const annotation class A15
}
class H16 {
value annotation class A16
}
class H17 {
inner annotation class A17
}
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_top_level_mutable_property_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"protected var p0 = 1
open var p1 = 1
final var p2 = 1
abstract var p3 = 1
sealed var p4 = 1
noinline var p5 = 1
crossinline var p6 = 1
operator var p7 = 1
override var p8 = 1
suspend var p9 = 1
tailrec var p10 = 1
infix var p11 = 1
reified var p12 = 1
vararg var p13 = 1
const var p14 = 1
value var p15 = 1
inner var p16 = 1
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_member_mutable_property_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"class H0 {
sealed var p0 = 1
}
class H1 {
noinline var p1 = 1
}
class H2 {
crossinline var p2 = 1
}
class H3 {
operator var p3 = 1
}
class H4 {
suspend var p4 = 1
}
class H5 {
tailrec var p5 = 1
}
class H6 {
infix var p6 = 1
}
class H7 {
reified var p7 = 1
}
class H8 {
vararg var p8 = 1
}
class H9 {
value var p9 = 1
}
class H10 {
inner var p10 = 1
}
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_mutable_constructor_property_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"class K0(sealed var x: Int)
class K1(operator var x: Int)
class K2(suspend var x: Int)
class K3(tailrec var x: Int)
class K4(infix var x: Int)
class K5(reified var x: Int)
class K6(inner var x: Int)
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_object_property_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"object H0 {
protected val p0 = 1
}
object H1 {
sealed val p1 = 1
}
object H2 {
noinline val p2 = 1
}
object H3 {
crossinline val p3 = 1
}
object H4 {
operator val p4 = 1
}
object H5 {
suspend val p5 = 1
}
object H6 {
tailrec val p6 = 1
}
object H7 {
infix val p7 = 1
}
object H8 {
reified val p8 = 1
}
object H9 {
vararg val p9 = 1
}
object H10 {
value val p10 = 1
}
object H11 {
inner val p11 = 1
}
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_object_function_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"object H0 {
protected fun f0() {}
}
object H1 {
sealed fun f1() {}
}
object H2 {
noinline fun f2() {}
}
object H3 {
crossinline fun f3() {}
}
object H4 {
lateinit fun f4() {}
}
object H5 {
reified fun f5() {}
}
object H6 {
vararg fun f6() {}
}
object H7 {
const fun f7() {}
}
object H8 {
value fun f8() {}
}
object H9 {
inner fun f9() {}
}
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_top_level_function_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"protected fun f0() {}
open fun f1() {}
final fun f2() {}
abstract fun f3() {}
sealed fun f4() {}
noinline fun f5() {}
crossinline fun f6() {}
override fun f7() {}
lateinit fun f8() {}
reified fun f9() {}
vararg fun f10() {}
const fun f11() {}
value fun f12() {}
inner fun f13() {}
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_member_function_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"open class H0 {
sealed fun f0() {}
}
open class H1 {
noinline fun f1() {}
}
open class H2 {
crossinline fun f2() {}
}
open class H3 {
lateinit fun f3() {}
}
open class H4 {
reified fun f4() {}
}
open class H5 {
vararg fun f5() {}
}
open class H6 {
const fun f6() {}
}
open class H7 {
value fun f7() {}
}
open class H8 {
inner fun f8() {}
}
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_top_level_property_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"protected val p0 = 1
open val p1 = 1
final val p2 = 1
abstract val p3 = 1
sealed val p4 = 1
noinline val p5 = 1
crossinline val p6 = 1
operator val p7 = 1
override val p8 = 1
suspend val p9 = 1
tailrec val p10 = 1
infix val p11 = 1
reified val p12 = 1
vararg val p13 = 1
value val p14 = 1
inner val p15 = 1
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_member_property_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"open class H0 {
sealed val p0 = 1
}
open class H1 {
noinline val p1 = 1
}
open class H2 {
crossinline val p2 = 1
}
open class H3 {
operator val p3 = 1
}
open class H4 {
suspend val p4 = 1
}
open class H5 {
tailrec val p5 = 1
}
open class H6 {
infix val p6 = 1
}
open class H7 {
reified val p7 = 1
}
open class H8 {
vararg val p8 = 1
}
open class H9 {
value val p9 = 1
}
open class H10 {
inner val p10 = 1
}
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_top_level_class_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"protected class C0
noinline class C1
crossinline class C2
operator class C3
override class C4
suspend class C5
tailrec class C6
lateinit class C7
infix class C8
reified class C9
vararg class C10
const class C11
inner class C12
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_nested_class_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"open class H0 {
noinline class C0
}
open class H1 {
crossinline class C1
}
open class H2 {
operator class C2
}
open class H3 {
override class C3
}
open class H4 {
suspend class C4
}
open class H5 {
tailrec class C5
}
open class H6 {
lateinit class C6
}
open class H7 {
infix class C7
}
open class H8 {
reified class C8
}
open class H9 {
vararg class C9
}
open class H10 {
const class C10
}
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_top_level_object_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"protected object O0
open object O1
abstract object O2
sealed object O3
inline object O4
noinline object O5
crossinline object O6
operator object O7
override object O8
suspend object O9
tailrec object O10
lateinit object O11
infix object O12
reified object O13
vararg object O14
const object O15
inner object O16
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_top_level_interface_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"protected interface I0
final interface I1
inline interface I2
noinline interface I3
crossinline interface I4
operator interface I5
override interface I6
suspend interface I7
tailrec interface I8
lateinit interface I9
infix interface I10
reified interface I11
vararg interface I12
const interface I13
value interface I14
inner interface I15
"#,
    );
}

#[test]
fn modifiers_rejected_on_a_constructor_property_are_named_like_kotlinc() {
    assert_matches_kotlinc(
        r#"class K0(sealed val x: Int)
class K1(operator val x: Int)
class K2(suspend val x: Int)
class K3(tailrec val x: Int)
class K4(infix val x: Int)
class K5(reified val x: Int)
class K6(inner val x: Int)
"#,
    );
}

#[test]
fn full_value_classes_admits_a_value_object() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "test.kt",
            "// LANGUAGE: +FullValueClasses\nvalue object A\nprotected fun f() {}\n",
        )],
        &[
            "-Xrender-internal-diagnostic-names".to_string(),
            "-XXLanguage:+FullValueClasses".to_string(),
        ],
    );
}

#[test]
fn a_context_parameter_keeps_its_own_modifiers() {
    common::expect_box_ok_with_stdlib(
        "// LANGUAGE: +ContextParameters\n\
         context(noinline ctx: () -> String) inline fun foo(): String = ctx()\n\
         fun box(): String = context({ \"OK\" }) { foo() }\n",
        "ContextParameterModifiers",
    );
}

#[test]
fn a_vararg_context_parameter_is_the_wrong_target_for_the_modifier() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "test.kt",
            "// LANGUAGE: +ContextParameters\n\
             context(vararg a: String)\n\
             fun test1() {}\n\
             \n\
             context(vararg a: String)\n\
             val property1: String\n\
             \x20   get() = \"\"\n",
        )],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

#[test]
fn an_inline_function_must_declare_its_function_typed_context_parameters_noinline() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "test.kt",
            "// LANGUAGE: +ContextParameters\n\
             context(ctx: () -> Unit) inline fun foo1() {\n\
             \x20   val ctxSink = ctx\n\
             }\n\
             \n\
             context(noinline ctx: () -> Unit) inline fun foo2() {\n\
             \x20   val ctxSink = ctx\n\
             }\n\
             \n\
             context(crossinline ctx: () -> Unit) inline fun foo3() {\n\
             \x20   val ctxSink = ctx\n\
             }\n\
             \n\
             context(ctx: String) inline fun bar1() {\n\
             \x20   val ctxSink = ctx\n\
             }\n",
        )],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

#[test]
fn an_inline_accessor_must_declare_its_function_typed_context_parameters_noinline() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "test.kt",
            "// LANGUAGE: +ContextParameters\n\
             context(noinline a: () -> String)\n\
             val property2: String\n\
             \x20   inline get() = \"\"\n\
             \n\
             context(crossinline a: () -> String)\n\
             val property3: String\n\
             \x20   inline get() = \"\"\n",
        )],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

#[test]
fn a_vararg_context_parameter_is_the_wrong_target_in_every_declaration_position() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "test.kt",
            "// LANGUAGE: +ContextParameters\n\
             class A {\n\
             \x20   context(vararg a: String) fun member() {}\n\
             \x20   context(vararg a: String) val p: String get() = \"\"\n\
             \x20   companion object {\n\
             \x20       context(vararg a: String) fun inCompanion() {}\n\
             \x20   }\n\
             }\n\
             enum class E {\n\
             \x20   X {\n\
             \x20       context(vararg a: String) fun inEntry() {}\n\
             \x20   };\n\
             }\n\
             fun outer() {\n\
             \x20   context(vararg a: String) fun local() {}\n\
             }\n",
        )],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

#[test]
fn an_inline_member_must_declare_its_function_typed_context_parameters_noinline() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "test.kt",
            "// LANGUAGE: +ContextParameters\n\
             class A {\n\
             \x20   context(ctx: () -> Unit) inline fun member() {\n\
             \x20       val ctxSink = ctx\n\
             \x20   }\n\
             \x20   context(a: () -> String)\n\
             \x20   val property: String\n\
             \x20       inline get() = \"\"\n\
             }\n",
        )],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

#[test]
fn an_inline_local_class_or_anonymous_object_member_must_declare_context_parameters_noinline() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "test.kt",
            "// LANGUAGE: +ContextParameters\n\
             class B { context(c: () -> Unit) inline fun m() { } }\n\
             fun f() { class L { context(c: () -> Unit) inline fun m() { } } }\n\
             fun g() { val x = object { context(c: () -> Unit) inline fun m() { } } }\n",
        )],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

#[test]
fn an_inline_local_class_or_anonymous_object_property_must_declare_context_parameters_noinline() {
    common::assert_error_blocks_match_kotlinc(
        &[(
            "test.kt",
            "// LANGUAGE: +ContextParameters\n\
             class B { context(c: () -> String) val p: String inline get() = \"\" }\n\
             fun f() { class L { context(c: () -> String) val p: String inline get() = \"\" } }\n\
             fun g() { val x = object { context(c: () -> String) val p: String inline get() = \"\" } }\n",
        )],
        &["-Xrender-internal-diagnostic-names".to_string()],
    );
}

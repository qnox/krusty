//! kotlinc's assignment compiler plugin, as krusty's native pass.
//!
//! `-Xplugin=assignment-compiler-plugin.jar -P plugin:org.jetbrains.kotlin.assignment:annotation=<fqname>`
//! makes `target = value`, where `target` is a non-local `val` property or a final Java field whose
//! type's class or a supertype carries the annotation, the call `target.assign(value)`. The call
//! resolves like any other: a member or an extension, with no `operator` modifier. Every class
//! krusty emits must equal the reference compiler's byte for byte, and `box()` must return `OK`.

use super::assignment_program::{
    java_library, GUARDED_AND_SELECTED_MAIN, JAVA_MAIN, KOTLIN_MAIN,
};
use super::common;
use super::compiler_plugin_fixture::{assert_same_classes_and_box, plugin_switches, PluginFixture};

const ASSIGNMENT_ID: &str = "org.jetbrains.kotlin.assignment";

fn assignment_switches(annotation: &str) -> Vec<String> {
    plugin_switches(
        "assignment-compiler-plugin.jar",
        ASSIGNMENT_ID,
        &[&format!("annotation={annotation}")],
    )
}

/// Member and extension `assign`, an annotation inherited from a superclass or an interface, a
/// top-level `val` (also package-qualified), an object's and a companion's `val`, an initializer,
/// an extension's and a scope function's implicit receiver; and a `var`, which stays an ordinary
/// assignment.
#[test]
fn val_assignments_call_assign_like_kotlinc() {
    let fixture = PluginFixture::new("assignment");
    let sources = [("Main.kt", KOTLIN_MAIN)];
    let switches = assignment_switches("k.Assignable");
    let reference = fixture.kotlinc("main", &sources, &[], &switches);
    let krusty = fixture.krusty("main", &sources, &[], &switches);
    assert_same_classes_and_box(&reference, &krusty, &[common::stdlib_jar()]);
}

/// `receiver?.name = value`, which evaluates its receiver once and the value only when it is
/// present, and the `val`s selected past an explicit receiver: a local class's, an anonymous
/// object's, a member extension, an extension, a generic member, an enum entry's and an object's.
#[test]
fn safe_and_explicit_receiver_val_assignments_call_assign_like_kotlinc() {
    let fixture = PluginFixture::new("assignment-receivers");
    let sources = [("Main.kt", GUARDED_AND_SELECTED_MAIN)];
    let switches = assignment_switches("k.VC");
    let reference = fixture.kotlinc("main", &sources, &[], &switches);
    let krusty = fixture.krusty("main", &sources, &[], &switches);
    assert_same_classes_and_box(&reference, &krusty, &[common::stdlib_jar()]);
}

/// A final Java field, instance or static, and a Java getter without a setter, of a Java class
/// carrying the annotation.
#[test]
fn java_fields_and_getters_call_assign_like_kotlinc() {
    let fixture = PluginFixture::new("assignment-java");
    let library = java_library();
    let sources = [("Main.kt", JAVA_MAIN)];
    let switches = assignment_switches("j.Assign");
    let classpath = [library.clone()];
    let reference = fixture.kotlinc("main", &sources, &classpath, &switches);
    let krusty = fixture.krusty("main", &sources, &classpath, &switches);
    assert_same_classes_and_box(&reference, &krusty, &[common::stdlib_jar(), library]);
}

const NON_UNIT_ASSIGN: &str = "package k\n\
annotation class Assignable\n\
@Assignable class R { fun assign(value: String): Int = 1 }\n\
@Assignable open class S { fun assign(value: String) = 1 }\n\
class T : S()\n\
fun T.assign(value: Int): String = \"\"\n\
@Assignable interface U { fun assign(value: Char): Int }\n\
class Holder { val r = R() }\n\
fun use(h: Holder) { h.r = \"s\" }\n";

/// An `assign` the plugin could call, on an annotated receiver, must return `Unit`: kotlinc rejects
/// the declaration at its result type (its name when inferred), and the assignment at its `=`.
#[test]
fn non_unit_assign_is_rejected_like_kotlinc() {
    let fixture = PluginFixture::new("assignment-non-unit");
    let sources = [("Main.kt", NON_UNIT_ASSIGN)];
    let switches = assignment_switches("k.Assignable");
    let reference = fixture.kotlinc_rejects("main", &sources, &[], &switches);
    assert_eq!(
        reference,
        "<fixture>/main/src/Main.kt:3:50: error: function 'assign' used for '=' overload must return 'Unit'.\n\
         @Assignable class R { fun assign(value: String): Int = 1 }\n\
         \x20                                                ^^^\n\
         <fixture>/main/src/Main.kt:4:32: error: function 'assign' used for '=' overload must return 'Unit'.\n\
         @Assignable open class S { fun assign(value: String) = 1 }\n\
         \x20                              ^^^^^^\n\
         <fixture>/main/src/Main.kt:6:27: error: function 'assign' used for '=' overload must return 'Unit'.\n\
         fun T.assign(value: Int): String = \"\"\n\
         \x20                         ^^^^^^\n\
         <fixture>/main/src/Main.kt:7:52: error: function 'assign' used for '=' overload must return 'Unit'.\n\
         @Assignable interface U { fun assign(value: Char): Int }\n\
         \x20                                                  ^^^\n\
         <fixture>/main/src/Main.kt:9:26: error: function 'assign' used for '=' overload must return 'Unit'.\n\
         fun use(h: Holder) { h.r = \"s\" }\n\
         \x20                        ^\n"
    );
    assert_eq!(
        fixture.krusty_rejects("main-krusty", &sources, &[], &switches),
        reference.replace("/main/", "/main-krusty/")
    );
}

const NO_APPLICABLE_MAIN: &str = r#"package k
annotation class Assignable
@Assignable class Bare
@Assignable class Member { fun assign(value: String) {} }
@Assignable class Ext
fun Ext.assign(value: String) {}
class Other
fun Other.assign(value: Int) {}
class Zed
fun <T : Zed> T.assign(value: T) {}
class Holder { val bare = Bare(); val member = Member(); val ext = Ext() }
fun use(h: Holder) {
    h.bare = 1
    h.member = 2
    h.ext = 3
}
"#;

const NO_APPLICABLE_SINGLE: &str = r#"package s
import k.Assignable
@Assignable class Lone
class Other
fun Other.assign(value: Int) {}
class Zed
fun <T : Zed> T.assign(value: T) {}
class Holder { val lone = Lone() }
fun use(h: Holder) { h.lone = "s" }
"#;

const NO_APPLICABLE_UNRESOLVED: &str = r#"package u
import k.Assignable
@Assignable class Lone
class Holder { val lone = Lone() }
fun use(h: Holder) { h.lone = 1 }
"#;

/// When `target.assign(value)` does not resolve, kotlinc reports the call's own diagnostics and
/// adds its error at the `=`: an argument mismatch of a member or extension `assign`; each
/// same-named extension a receiver type mismatch rejects, in declaration order, or only the one more
/// specific than the others (a non-generic one over a generic one); and an unresolved reference
/// when no `assign` is in scope.
#[test]
fn inapplicable_assign_is_rejected_like_kotlinc() {
    let fixture = PluginFixture::new("assignment-no-applicable");
    let sources = [
        ("Main.kt", NO_APPLICABLE_MAIN),
        ("Single.kt", NO_APPLICABLE_SINGLE),
        ("Unresolved.kt", NO_APPLICABLE_UNRESOLVED),
    ];
    let switches = assignment_switches("k.Assignable");
    let reference = fixture.kotlinc_rejects("main", &sources, &[], &switches);
    let bare = super::diagnostics_parity_support::expected_wrong_receiver_suffix("Bare");
    let lone = super::diagnostics_parity_support::expected_wrong_receiver_suffix("Lone");
    assert_eq!(
        reference,
        format!("<fixture>/main/src/Main.kt:13:5: error: none of the following candidates is applicable:\n\
         \n\
         fun Ext.assign(value: String): Unit:\n\
         \x20 Candidate 'fun Ext.assign(value: String): Unit' is inapplicable because of a receiver type mismatch.{bare}\n\
         \n\
         fun Other.assign(value: Int): Unit:\n\
         \x20 Candidate 'fun Other.assign(value: Int): Unit' is inapplicable because of a receiver type mismatch.{bare}\n\
         \n\
         fun <T : Zed> T.assign(value: T): Unit:\n\
         \x20 Candidate 'fun <T : Zed> T.assign(value: T): Unit' is inapplicable because of a receiver type mismatch.{bare}\n\
         \x20   h.bare = 1\n\
         \x20   ^^^^^^\n\
         <fixture>/main/src/Main.kt:13:12: error: no applicable 'assign' function found for '=' overload.\n\
         \x20   h.bare = 1\n\
         \x20          ^\n\
         <fixture>/main/src/Main.kt:14:14: error: no applicable 'assign' function found for '=' overload.\n\
         \x20   h.member = 2\n\
         \x20            ^\n\
         <fixture>/main/src/Main.kt:14:16: error: argument type mismatch: actual type is 'Int', but 'String' was expected.\n\
         \x20   h.member = 2\n\
         \x20              ^\n\
         <fixture>/main/src/Main.kt:15:11: error: no applicable 'assign' function found for '=' overload.\n\
         \x20   h.ext = 3\n\
         \x20         ^\n\
         <fixture>/main/src/Main.kt:15:13: error: argument type mismatch: actual type is 'Int', but 'String' was expected.\n\
         \x20   h.ext = 3\n\
         \x20           ^\n\
         <fixture>/main/src/Single.kt:9:22: error: candidate 'fun Other.assign(value: Int): Unit' is inapplicable because of a receiver type mismatch.{lone}\n\
         fun use(h: Holder) {{ h.lone = \"s\" }}\n\
         \x20                    ^^^^^^\n\
         <fixture>/main/src/Single.kt:9:29: error: no applicable 'assign' function found for '=' overload.\n\
         fun use(h: Holder) {{ h.lone = \"s\" }}\n\
         \x20                           ^\n\
         <fixture>/main/src/Unresolved.kt:5:22: error: unresolved reference 'assign' on receiver of type 'Lone'.\n\
         fun use(h: Holder) {{ h.lone = 1 }}\n\
         \x20                    ^^^^^^\n\
         <fixture>/main/src/Unresolved.kt:5:29: error: no applicable 'assign' function found for '=' overload.\n\
         fun use(h: Holder) {{ h.lone = 1 }}\n\
         \x20                           ^\n")
    );
    assert_eq!(
        fixture.krusty_rejects("main-krusty", &sources, &[], &switches),
        reference.replace("/main/", "/main-krusty/")
    );
}

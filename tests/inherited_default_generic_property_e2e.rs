use super::common;

#[test]
fn inherited_default_generic_extension_properties_match_kotlinc_module() {
    let source = r#"
interface I {
    val <T> T.id: T
        get() = this
}

interface BoundI<E> {
    val <T : E> T.boundId: T
        get() = this

    var <T : E> T.slot: T
        get() = this
        set(value) {}
}

class Impl : I, BoundI<CharSequence>

fun box(): String {
    val obj = object : I {}
    val impl = Impl()
    val a = with(obj) { "O".id }
    val b = with(impl) {
        val k: CharSequence = "K"
        k.slot = k
        k.boundId.toString()
    }
    return a + b
}
"#;
    let classes =
        common::classes_against_kotlinc_module(&[("InheritedGenericProperty.kt", source)]);
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
    common::expect_box_ok_with_stdlib(source, "InheritedGenericProperty");
}

#[test]
fn inherited_default_generic_extension_properties_match_kotlinc_library() {
    const LIBRARY: &str = r#"
package lib

interface DepI<E> {
    val <T> T.id: T
        get() = this

    var <T : E> T.slot: T
        get() = this
        set(value) {}
}
"#;
    const USE: &str = r#"
import lib.*

class Impl : DepI<CharSequence>

fun box(): String {
    val obj = object : DepI<String> {}
    val impl = Impl()
    val first = with(obj) { "O".id }
    val second = with(impl) {
        val k: CharSequence = "K"
        k.slot = k
        k.slot.toString()
    }
    return first + second
}
"#;
    assert_eq!(
        common::expect_box_run_against_kotlinc(LIBRARY, USE)
            .expect("reference kotlinc is provisioned"),
        "OK"
    );
    let classes = common::classes_against_kotlinc_lib("UseDep", &[("Lib.kt", LIBRARY)], USE)
        .expect("reference kotlinc is provisioned");
    let differences = classes.differences();
    assert!(differences.is_empty(), "{}", differences.join("\n\n"));
}

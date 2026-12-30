//! Local classes that take one JVM class name, as sibling blocks of a function and overloads of
//! one name do: kotlinc reports the clash at each declaration, its modifiers included.

use super::common;

#[test]
fn local_classes_of_one_name_clash_at_each_declaration() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "Siblings.kt",
        r#"package p.q
annotation class M
fun f() {
    if (true) {
        @M
        open class A
    }
    if (true) {
        data class A(val x: Int)
    }
    if (true) {
        class B { inner class C }
        class D { fun g() = object {} }
    }
    if (true) {
        class B { inner class C }
        class D { fun g() = object {} }
    }
}
fun three() {
    if (true) { class T }
    if (true) { class T }
    if (true) { class T }
}
fun over(x: Int) {
    class L
}
fun over(x: String) {
    class L
}
fun nested(): Any {
    class A { inner class B { fun c() = object {} } }
    if (true) { class A { inner class B { fun c() = object {} } }; println(A().B().c()) }
    return A().B().c()
}
"#,
    )]);
}

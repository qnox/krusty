//! An actual class's `override` of a member its supertype declares must not make the `expect`
//! class's same-named member an override: the expect header has no supertypes, so it would be
//! reported as overriding nothing, which kotlinc never does.

use super::common;

const COMMON: &str = r#"
// LANGUAGE: +MultiPlatformProjects

expect class Foo {
    fun foo(param: Int = 1)
}
"#;

const PLATFORM: &str = r#"
open class Base {
    open fun foo(param: Int) {}
}

actual class Foo : Base() {
    actual override fun foo(param: Int) {}
}

fun box(): String {
    Foo().foo()
    return "OK"
}
"#;

#[test]
fn actual_override_of_a_supertype_member_leaves_the_expect_member_alone() {
    common::expect_box_ok_files_with_stdlib(
        &[("common.kt", COMMON), ("platform.kt", PLATFORM)],
        "expect actual override",
    );
}

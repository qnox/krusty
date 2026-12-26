//! A concrete class whose supertypes are interfaces alone owes every abstract member they declare.
//! kotlinc reports `ABSTRACT_MEMBER_NOT_IMPLEMENTED` at the class, rendering each missing member.

use super::common;

#[test]
fn a_kotlin_interface_from_the_library_leaves_members_unimplemented() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "class K : CharSequence\nclass L : Comparable<Int>\n",
    )]);
}

#[test]
fn a_java_interface_leaves_its_method_unimplemented() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "class R : java.lang.Runnable\nclass T : java.util.concurrent.Callable<String>\n",
    )]);
}

#[test]
fn an_implementing_class_is_accepted() {
    common::expect_box_ok_with_stdlib(
        "class Task : Runnable { override fun run() {} }\n\
         class Name(private val text: String) : CharSequence by text\n\
         fun box(): String = if (Name(\"OK\").length == 2) \"OK\" else \"FAIL\"\n",
        "ImplementedInterfaces",
    );
}

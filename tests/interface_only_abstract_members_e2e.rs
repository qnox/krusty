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

#[test]
fn a_supertype_that_does_not_resolve_leaves_the_resolved_interface_obligations() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "class A : Runnable, Unresolved\n\
         class G : Runnable, Comparable<in Int>\n",
    )]);
}

#[test]
fn a_supertype_that_is_not_a_usable_type_owes_nothing() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "class B : Comparable\nclass D : Comparable<Int, Int>\n",
    )]);
}

#[test]
fn a_deprecated_interface_still_leaves_its_members_unimplemented() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "class C : java.util.Observer\n",
    )]);
}

#[test]
fn an_override_with_the_wrong_result_is_the_implementation_and_only_its_result_is_reported() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "interface Source<T> { fun required(): T }\n\
         class Wrong : Source<String> {\n\
         \x20   override fun required(): Int = 1\n\
         }\n",
    )]);
}

#[test]
fn a_collection_without_is_empty_leaves_it_unimplemented() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "class Z : Collection<String> {\n\
         \x20   override val size = 0\n\
         \x20   override fun contains(element: String) = false\n\
         \x20   override fun containsAll(elements: Collection<String>) = false\n\
         \x20   override fun iterator(): Iterator<String> = emptyList<String>().iterator()\n\
         }\n\
         class Y : Map<String, Int> {\n\
         \x20   override val size = 0\n\
         \x20   override val keys = emptySet<String>()\n\
         \x20   override val values = emptyList<Int>()\n\
         \x20   override val entries = emptySet<Map.Entry<String, Int>>()\n\
         \x20   override fun containsKey(key: String) = false\n\
         \x20   override fun containsValue(value: Int) = false\n\
         \x20   override fun get(key: String): Int? = null\n\
         }\n",
    )]);
}

#[test]
fn a_collection_that_implements_is_empty_is_accepted() {
    common::expect_box_ok_with_stdlib(
        "class Z : Collection<String> {\n\
         \x20   override val size = 0\n\
         \x20   override fun isEmpty() = true\n\
         \x20   override fun contains(element: String) = false\n\
         \x20   override fun containsAll(elements: Collection<String>) = false\n\
         \x20   override fun iterator(): Iterator<String> = emptyList<String>().iterator()\n\
         }\n\
         abstract class A : java.util.AbstractList<String>()\n\
         class L : java.util.AbstractList<String>() {\n\
         \x20   override val size = 0\n\
         \x20   override fun get(index: Int) = \"\"\n\
         }\n\
         fun box(): String = if (Z().isEmpty() && L().isEmpty()) \"OK\" else \"FAIL\"\n",
        "CollectionIsEmpty",
    );
}

#[test]
fn a_kotlin_property_implements_a_java_getter_an_interface_declares() {
    common::assert_sources_accepted_like_kotlinc(
        &[
            (
                "B.java",
                "public abstract class B extends A {\n    @Override\n    public int getX() { return 0; }\n}\n",
            ),
            (
                "C.java",
                "public interface C {\n    int getX();\n    int getY();\n}\n",
            ),
            ("D.java", "public abstract class D extends B implements C {}\n"),
            (
                "main.kt",
                "abstract class A {\n    open val x: Int\n        get() = 1\n    open val y: Int\n        get() = 2\n}\n\nclass DImpl : D()\n",
            ),
        ],
        &[],
    );
}

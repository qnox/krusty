//! A `super` access that names a superclass whose own declaration is abstract is
//! `ABSTRACT_SUPER_CALL`, even when a class above it implements the interface by delegation: the
//! nearest declaration of the member ends the search, whether it is the delegating class's own
//! override or an abstract redeclaration between the two classes.

use super::common;

#[test]
fn an_abstract_override_between_a_delegating_class_and_its_subclass_is_abstract_super_call() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "interface Ch { fun send(x: Int): String; val name: String }\n\
         open class Del(c: Ch) : Ch by c\n\
         abstract class Mid(c: Ch) : Del(c) {\n\
         \x20   abstract override fun send(x: Int): String\n\
         \x20   abstract override val name: String\n\
         }\n\
         class Leaf(c: Ch) : Mid(c) {\n\
         \x20   override fun send(x: Int): String = super.send(x)\n\
         \x20   override val name: String get() = super.name\n\
         }\n",
    )]);
}

#[test]
fn an_abstract_member_declared_by_the_direct_superclass_is_abstract_super_call() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "abstract class A { abstract fun f(): Int; abstract val x: Int }\n\
         class B : A() {\n\
         \x20   override fun f(): Int = super.f()\n\
         \x20   override val x: Int get() = super.x\n\
         }\n",
    )]);
}

#[test]
fn a_delegating_class_that_declares_the_member_itself_ends_the_search() {
    common::assert_named_error_blocks_match_kotlinc(&[(
        "test.kt",
        "interface Ch { fun send(x: Int): String; val name: String }\n\
         abstract class Del(c: Ch) : Ch by c {\n\
         \x20   abstract override fun send(x: Int): String\n\
         \x20   abstract override val name: String\n\
         }\n\
         class Leaf(c: Ch) : Del(c) {\n\
         \x20   override fun send(x: Int): String = super.send(x)\n\
         \x20   override val name: String get() = super.name\n\
         }\n",
    )]);
}

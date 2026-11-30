//! A class literal (`B::class`) marks no line of its own in kotlinc, so a call argument that is one
//! leaves its line to the next operand that marks one. Its `.java` is kotlinc's `JavaClassProperty`
//! intrinsic, which marks its line before the literal.

use super::common;

#[test]
fn an_unbound_class_literal_marks_no_line_but_its_java_class_does() {
    let classes = common::classes_against_kotlinc_module(&[(
        "Literals.kt",
        "package literals\n\
         \n\
         class B\n\
         \n\
         class C {\n\
         \x20   val kClass: Any = B::class\n\
         }\n\
         \n\
         fun same(a: Any?, b: Any?) {}\n\
         \n\
         fun compare(c: C) {\n\
         \x20   same(\n\
         \x20       B::class, c.kClass)\n\
         \x20   same(1, 2)\n\
         }\n\
         \n\
         fun only() {\n\
         \x20   same(1, 2)\n\
         \x20   same(String::class,\n\
         \x20       Int::class)\n\
         }\n\
         \n\
         fun javaClasses() {\n\
         \x20   val k =\n\
         \x20       B::class.java\n\
         \x20   same(k, 1)\n\
         \x20   same(\n\
         \x20       B::class.java, 2)\n\
         }\n",
    )]);
    let differences = classes.differences();
    assert!(
        differences.is_empty(),
        "classes differ from kotlinc's:\n\n{}",
        differences.join("\n\n")
    );
}

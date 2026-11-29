//! A class of the program that implements a FUNCTION TYPE.
//!
//! A call through a function type finds the function value's body by the call's operand count
//! (the function protocol, `native::interface_calls`), passing and reading references, because that
//! is the one signature every function value shares. A class whose `invoke` carries machine
//! integers — `class A : (Int) -> Int` — cannot be that body: a caller would read an integer as a
//! pointer. It takes a slot of its own and a converting bridge, which forwards by DISPATCH so that
//! a further subclass's override is reached through the same bridge.
//!
//! Every expectation is kotlinc's, taken by running the same program under it.

use super::common::{
    expect_box_ok_with_stdlib, expect_native_box, expect_native_decline, kotlinc_box_result,
};

/// Require kotlinc's answer, krusty's JVM answer and the NATIVE answer to agree.
fn every_backend_agrees_with_kotlinc(stem: &str, source: &str) {
    assert_eq!(
        kotlinc_box_result(source),
        "OK",
        "{stem}: unexpected kotlinc result"
    );
    expect_box_ok_with_stdlib(source, stem);
    expect_native_box(source, stem, "OK");
}

/// References throughout: the method stands in the fixed number itself.
#[test]
fn an_invoke_of_references_takes_the_function_slot() {
    let source = "class A : (String) -> String {\n\
         \x20   override fun invoke(p: String): String = p\n\
         }\n\
         fun box(): String {\n\
         \x20   val f: (String) -> String = A()\n\
         \x20   return f(\"OK\")\n\
         }\n";
    every_backend_agrees_with_kotlinc("InvokeOfReferences", source);
}

/// MACHINE INTEGERS, which is the shape that needs the stand-in: the operand is unboxed on the way
/// in and the answer boxed on the way out.
#[test]
fn an_invoke_of_machine_operands_is_reached_through_a_stand_in() {
    let source = "class A : (Int) -> Int {\n\
         \x20   override fun invoke(p: Int): Int = p + 1\n\
         }\n\
         fun box(): String {\n\
         \x20   val f: (Int) -> Int = A()\n\
         \x20   return if (f(1) == 2) \"OK\" else \"fail \" + f(1)\n\
         }\n";
    every_backend_agrees_with_kotlinc("InvokeOfMachineOperands", source);
}

/// The method is still reachable by its OWN name, at its own slot, which is what the stand-in
/// forwards through.
#[test]
fn the_method_keeps_its_own_slot() {
    let source = "class A : (Int) -> Int {\n\
         \x20   override fun invoke(p: Int): Int = p + 1\n\
         }\n\
         fun box(): String {\n\
         \x20   val a = A()\n\
         \x20   if (a.invoke(1) != 2) return \"fail direct\"\n\
         \x20   val f: (Int) -> Int = a\n\
         \x20   if (f(1) != 2) return \"fail through the type\"\n\
         \x20   return \"OK\"\n\
         }\n";
    every_backend_agrees_with_kotlinc("InvokeKeepsItsOwnSlot", source);
}

/// A `Unit` answer: the stand-in has a reference to hand back where the body produces no machine
/// value at all, and the runtime's singleton is that value.
#[test]
fn a_unit_answer_crosses_the_stand_in() {
    let source = "var seen = 0\n\
         class A : (Int) -> Unit {\n\
         \x20   override fun invoke(p: Int) { seen += p }\n\
         }\n\
         fun box(): String {\n\
         \x20   val f: (Int) -> Unit = A()\n\
         \x20   f(2)\n\
         \x20   f(3)\n\
         \x20   return if (seen == 5) \"OK\" else \"fail \" + seen\n\
         }\n";
    every_backend_agrees_with_kotlinc("InvokeAnsweringUnit", source);
}

/// SEVERAL operands of mixed representation, so the conversion is pinned per position rather than
/// inferred from a single one.
#[test]
fn every_operand_converts_at_its_own_position() {
    let source = "class A : (Int, String, Boolean) -> String {\n\
         \x20   override fun invoke(n: Int, s: String, b: Boolean): String =\n\
         \x20       if (b) s + n else \"no\"\n\
         }\n\
         fun box(): String {\n\
         \x20   val f: (Int, String, Boolean) -> String = A()\n\
         \x20   val said = f(1, \"OK\", true)\n\
         \x20   return if (said == \"OK1\") \"OK\" else \"fail \" + said\n\
         }\n";
    every_backend_agrees_with_kotlinc("InvokeMixedOperands", source);
}

/// The stand-in forwards by DISPATCH, so a SUBCLASS's override is reached through the same number.
#[test]
fn a_subclasss_override_is_reached_through_the_stand_in() {
    let source = "open class A : (Int) -> Int {\n\
         \x20   override fun invoke(p: Int): Int = p + 1\n\
         }\n\
         class B : A() {\n\
         \x20   override fun invoke(p: Int): Int = p + 10\n\
         }\n\
         fun box(): String {\n\
         \x20   val f: (Int) -> Int = B()\n\
         \x20   return if (f(1) == 11) \"OK\" else \"fail \" + f(1)\n\
         }\n";
    every_backend_agrees_with_kotlinc("InvokeSubclassThroughStandIn", source);
}

/// An `object` rather than a class, which is the spelling the corpus uses most.
#[test]
fn an_object_implements_a_function_type_too() {
    let source = "object Doubler : (Int) -> Int {\n\
         \x20   override fun invoke(p: Int): Int = p * 2\n\
         }\n\
         fun apply(f: (Int) -> Int, n: Int): Int = f(n)\n\
         fun box(): String =\n\
         \x20   if (apply(Doubler, 21) == 42) \"OK\" else \"fail \" + apply(Doubler, 21)\n";
    every_backend_agrees_with_kotlinc("InvokeObjectFunctionType", source);
}

/// TWO function types at once put two `invoke`s on one class. Each operand count has its own
/// function slot, so a call through either type reaches its own body.
#[test]
fn two_function_types_at_once_each_reach_their_own_body() {
    let source = "var result = \"\"\n\
         object Test : () -> Unit, (Boolean) -> Unit {\n\
         \x20   override fun invoke() { result += \"O\" }\n\
         \x20   override fun invoke(p1: Boolean) { if (p1) result += \"K\" }\n\
         }\n\
         fun box(): String {\n\
         \x20   val nullary: () -> Unit = Test\n\
         \x20   val unary: (Boolean) -> Unit = Test\n\
         \x20   nullary()\n\
         \x20   unary(true)\n\
         \x20   return result\n\
         }\n";
    every_backend_agrees_with_kotlinc("TwoFunctionTypes", source);
}

/// Two named interfaces, each inheriting a function type of its own arity, put two `invoke`s on a
/// class that names neither function type itself. Each is reached through its own slot, exactly as
/// when the class names both function types directly.
#[test]
fn two_function_types_through_named_interfaces_each_reach_their_own_body() {
    let source = "interface Nullary : () -> String\n\
         interface Unary : (Int) -> String\n\
         class Both : Nullary, Unary {\n\
         \x20   override fun invoke(): String = \"O\"\n\
         \x20   override fun invoke(p1: Int): String = \"K\"\n\
         }\n\
         fun box(): String {\n\
         \x20   val nullary: () -> String = Both()\n\
         \x20   val unary: (Int) -> String = Both()\n\
         \x20   return nullary() + unary(1)\n\
         }\n";
    every_backend_agrees_with_kotlinc("TwoFunctionTypesThroughInterfaces", source);
}

/// Three arities, with every operand a reference, a machine value, and a mix, so the one class
/// holds a direct body in one number and converting stand-ins in others.
#[test]
fn three_arities_mix_direct_bodies_and_stand_ins() {
    let source = "class Many : () -> String, (Int) -> String, (String, Int, Boolean) -> String {\n\
         \x20   override fun invoke(): String = \"a\"\n\
         \x20   override fun invoke(p1: Int): String = \"n\" + (p1 + 1)\n\
         \x20   override fun invoke(p1: String, p2: Int, p3: Boolean): String =\n\
         \x20       if (p3) p1 + p2 else \"no\"\n\
         }\n\
         fun box(): String {\n\
         \x20   val m = Many()\n\
         \x20   val f0: () -> String = m\n\
         \x20   val f1: (Int) -> String = m\n\
         \x20   val f3: (String, Int, Boolean) -> String = m\n\
         \x20   if (f0() != \"a\") return \"fail arity 0\"\n\
         \x20   if (f1(41) != \"n42\") return \"fail arity 1\"\n\
         \x20   if (f3(\"b\", 2, true) != \"b2\") return \"fail arity 3\"\n\
         \x20   return \"OK\"\n\
         }\n";
    every_backend_agrees_with_kotlinc("ThreeFunctionArities", source);
}

/// A subclass that becomes a function of another arity than its superclass, and overrides the
/// superclass's own: each call reaches the most derived body of its arity.
#[test]
fn a_subclass_adds_an_arity_and_overrides_another() {
    let source = "open class A : (Int) -> String {\n\
         \x20   override fun invoke(p: Int): String = \"a\" + (p + 1)\n\
         \x20   open fun member(): String = \"A\"\n\
         }\n\
         class B : A(), () -> String {\n\
         \x20   override fun invoke(p: Int): String = \"b\" + (p + 10)\n\
         \x20   override fun invoke(): String = \"B\"\n\
         \x20   override fun member(): String = \"b\"\n\
         }\n\
         fun box(): String {\n\
         \x20   val unary: (Int) -> String = B()\n\
         \x20   val nullary: () -> String = B()\n\
         \x20   val base: A = B()\n\
         \x20   if (unary(1) != \"b11\") return \"fail unary\"\n\
         \x20   if (nullary() != \"B\") return \"fail nullary\"\n\
         \x20   if (base.member() != \"b\") return \"fail member through the base\"\n\
         \x20   return \"OK\"\n\
         }\n";
    every_backend_agrees_with_kotlinc("SubclassAddsFunctionArity", source);
}

/// Several function types alongside a lambda of a third arity in the same program: the lambda's
/// table and the class's agree on the number each arity is read from.
#[test]
fn lambdas_and_multi_function_classes_share_the_numbers() {
    let source = "class Pair2 : (String) -> String, (String, String) -> String {\n\
         \x20   override fun invoke(p1: String): String = p1 + \"1\"\n\
         \x20   override fun invoke(p1: String, p2: String): String = p1 + p2\n\
         }\n\
         fun twice(f: (String) -> String, s: String): String = f(f(s))\n\
         fun both(f: (String, String) -> String): String = f(\"O\", \"K\")\n\
         fun box(): String {\n\
         \x20   val p = Pair2()\n\
         \x20   if (twice(p, \"x\") != \"x11\") return \"fail unary\"\n\
         \x20   if (twice({ it + \"!\" }, \"x\") != \"x!!\") return \"fail lambda\"\n\
         \x20   if (both(p) != \"OK\") return \"fail binary\"\n\
         \x20   return both { a, b -> a + b }\n\
         }\n";
    every_backend_agrees_with_kotlinc("LambdasAndMultiFunctionClasses", source);
}

/// A lambda wider than the 22 operands `Function22` declares is a `FunctionN`, whose `invoke` every
/// wide arity shares one number for.
#[test]
fn a_lambda_wider_than_22_operands_is_called_through_the_wide_number() {
    let params = (1..=23)
        .map(|n| format!("p{n}: Int"))
        .collect::<Vec<_>>()
        .join(", ");
    let types = ["Int"; 23].join(", ");
    let args = (1..=23)
        .map(|n| n.to_string())
        .collect::<Vec<_>>()
        .join(", ");
    let source = format!(
        "fun box(): String {{\n\
         \x20   val f: ({types}) -> Int = {{ {params} -> p23 + p1 }}\n\
         \x20   return if (f({args}) == 24) \"OK\" else \"fail\"\n\
         }}\n"
    );
    every_backend_agrees_with_kotlinc("WideLambda", &source);
}

/// A function type of more than 22 parameters has no `Function23` or wider to declare `invoke` on,
/// so nothing records which method is the function's body, and a call through the type would reach
/// an empty function slot. It declines rather than choosing a method by its name.
#[test]
fn a_function_type_wider_than_22_parameters_declines() {
    let params = (1..=23)
        .map(|n| format!("p{n}: Int"))
        .collect::<Vec<_>>()
        .join(", ");
    let types = ["Int"; 23].join(", ");
    let args = ["1"; 23].join(", ");
    expect_native_decline(
        &format!(
            "class Wide : ({types}) -> Int {{\n\
             \x20   override fun invoke({params}): Int = p23\n\
             }}\n\
             fun box(): String = if (Wide()({args}) == 1) \"OK\" else \"fail\"\n"
        ),
        "WideFunctionType",
        "a function type of 23 parameters",
    );
}

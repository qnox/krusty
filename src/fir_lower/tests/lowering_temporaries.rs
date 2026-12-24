//! Which compiler temporaries common lowering materializes. kotlinc's FIR-to-IR and its IR lowerings
//! decide which temporaries exist; every one krusty adds or drops shifts the slots of the locals
//! after it, so these shapes follow kotlinc's rather than an arbitrary snapshot policy.

use super::*;

/// The unnamed declarations lowering materialized whose initializer satisfies `init`.
fn temporaries_initialized_by(ir: &IrFile, init: impl Fn(&IrExpr) -> bool) -> usize {
    ir.exprs
        .iter()
        .filter(|expression| {
            matches!(
                expression,
                IrExpr::Variable {
                    init: Some(value),
                    named: false,
                    ..
                } if init(ir.expr(*value))
            )
        })
        .count()
}

fn is_value_read(expression: &IrExpr) -> bool {
    matches!(expression, IrExpr::GetValue(_))
}

/// A destructuring declaration of an immutable binding reads that binding for every component, as
/// kotlinc does once `JvmOptimizationLowering` has removed the `<destruct>` temporary.
#[test]
fn destructuring_an_immutable_binding_reads_it_for_every_component() {
    let ir = lower_single_source(
        "data class P(val a: String, val b: Int)\n\
         fun parameter(p: P): String { val (a, b) = p; return a + b }\n\
         fun local(): String { val p = P(\"x\", 1); val (a, b) = p; return a + b }\n",
        "DestructureStable",
    );
    assert_eq!(temporaries_initialized_by(&ir, is_value_read), 0);
}

/// The slot of the one local declaration named `name`.
fn named_slot(ir: &IrFile, name: &str) -> u32 {
    let mut slots = ir.value_names.iter().filter_map(|(declaration, declared)| {
        match (declared == name).then(|| ir.expr(*declaration)) {
            Some(IrExpr::Variable { index, .. }) => Some(*index),
            _ => None,
        }
    });
    let slot = slots.next().expect("named local declaration");
    assert!(slots.next().is_none(), "one local named {name}");
    slot
}

/// A mutable binding can change between component calls in general, so its value is kept in a
/// temporary, and so is a container that is not a plain read.
#[test]
fn destructuring_a_mutable_binding_or_a_call_keeps_its_container() {
    let ir = lower_single_source(
        "data class P(val a: String, val b: Int)\n\
         fun make(): P = P(\"x\", 1)\n\
         fun variable(): String { var p = make(); val (a, b) = p; p = make(); return a + b + p }\n",
        "DestructureMutable",
    );
    let container = named_slot(&ir, "p");
    assert_eq!(
        temporaries_initialized_by(
            &ir,
            |init| matches!(init, IrExpr::GetValue(slot) if *slot == container)
        ),
        1
    );

    let ir = lower_single_source(
        "data class P(val a: String, val b: Int)\n\
         fun make(): P = P(\"x\", 1)\n\
         fun call(): String { val (a, b) = make(); return a + b }\n",
        "DestructureCall",
    );
    assert_eq!(
        temporaries_initialized_by(&ir, |init| matches!(
            init,
            IrExpr::Call {
                callee: call_callee,
                ..
            } if matches!(&**call_callee, Callee::Local { .. })
        )),
        1
    );
}

/// Every `when` subject is kotlinc's `tmp_subject`, a read of a parameter or an immutable local
/// included: `JvmOptimizationLowering` keeps a subject temporary initialized from a variable.
#[test]
fn a_when_subject_is_held_even_when_it_reads_an_immutable_binding() {
    let ir = lower_single_source(
        "fun parameter(x: String): Int = when (x) { \"a\" -> 1; \"b\" -> 2; else -> 3 }\n",
        "WhenSubjectParameter",
    );
    assert_eq!(temporaries_initialized_by(&ir, is_value_read), 1);

    let ir = lower_single_source(
        "fun local(p: Int): Int { val x = p + 1; return when (x) { 1 -> 5; 7 -> 8; else -> 3 } }\n",
        "WhenSubjectLocal",
    );
    let subject = named_slot(&ir, "x");
    assert_eq!(
        temporaries_initialized_by(
            &ir,
            |init| matches!(init, IrExpr::GetValue(slot) if *slot == subject)
        ),
        1
    );
}

#[test]
fn a_literal_when_subject_stays_in_a_common_temporary() {
    let ir = lower_single_source(
        r#"fun literal(): Int = when ("a") { "a" -> 1; else -> 2 }"#,
        "WhenSubjectLiteral",
    );
    assert_eq!(
        temporaries_initialized_by(&ir, |init| matches!(
            init,
            IrExpr::Const(crate::ir::IrConst::String(_))
        )),
        1
    );
}

/// `x as? T` of an immutable binding tests and casts the binding itself (kotlinc's `irLetS` binds an
/// immutable `IrGetValue` without a temporary); a mutable one is evaluated once into a temporary.
#[test]
fn a_safe_cast_of_an_immutable_binding_needs_no_temporary() {
    let ir = lower_single_source(
        "class S(val n: Int)\n\
         fun parameter(x: Any): Int { val r = x as? S; return r?.n ?: 0 }\n",
        "SafeCastStable",
    );
    let cast_operands = |ir: &IrFile| {
        ir.exprs
            .iter()
            .filter_map(|expression| match expression {
                IrExpr::TypeOp {
                    op: IrTypeOp::Cast,
                    arg,
                    ..
                } => Some(*arg),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let operands = cast_operands(&ir);
    assert_eq!(operands.len(), 1);
    assert!(matches!(ir.expr(operands[0]), IrExpr::GetValue(0)));
    assert_eq!(
        temporaries_initialized_by(&ir, |init| matches!(init, IrExpr::GetValue(0))),
        0
    );

    let ir = lower_single_source(
        "class S(val n: Int)\n\
         fun variable(y: Any): Int { var x = y; val r = x as? S; x = 1; return r?.n ?: 0 }\n",
        "SafeCastMutable",
    );
    let variable = named_slot(&ir, "x");
    assert_eq!(
        temporaries_initialized_by(
            &ir,
            |init| matches!(init, IrExpr::GetValue(slot) if *slot == variable)
        ),
        1
    );
}

/// What each unnamed declaration of the one lowered `Array(size, init)` block holds, in order;
/// the declarations of the loop body come last.
fn array_constructor_temporaries(ir: &IrFile) -> Vec<&'static str> {
    let block = ir
        .exprs
        .iter()
        .find_map(|expression| match expression {
            IrExpr::Block { stmts, .. }
                if stmts
                    .iter()
                    .any(|statement| matches!(ir.expr(*statement), IrExpr::While { .. })) =>
            {
                Some(stmts.clone())
            }
            _ => None,
        })
        .expect("array constructor loop block");
    let kind = |value: u32| match ir.expr(value) {
        IrExpr::Const(IrConst::Int(0)) => "index",
        IrExpr::NewArray { .. } => "array",
        IrExpr::GetValue(_) => "read",
        _ => "value",
    };
    let mut kinds = Vec::new();
    for statement in &block {
        match ir.expr(*statement) {
            IrExpr::Variable {
                init: Some(value),
                named: false,
                ..
            } => kinds.push(kind(*value)),
            IrExpr::While { body, .. } => {
                let IrExpr::Block { stmts, .. } = ir.expr(*body) else {
                    panic!("array constructor loop body is a block")
                };
                for statement in stmts {
                    if let IrExpr::Variable {
                        init: Some(value),
                        named: false,
                        ..
                    } = ir.expr(*statement)
                    {
                        kinds.push(if kind(*value) == "read" {
                            "element index"
                        } else {
                            "value"
                        });
                    }
                }
            }
            _ => {}
        }
    }
    kinds
}

/// `Array(size) { init }` in kotlinc's `ArrayConstructorLowering` order: the index first, the size
/// only when it is not a constant or a stable read, the array, then the element index inside the
/// loop, onto which the lambda's parameter is remapped (no local of its own) and whose captured
/// stable values it reads in place.
#[test]
fn array_constructor_temporaries_follow_kotlinc_order() {
    let ir = lower_single_source(
        "fun f(n: Int, m: Int): IntArray = IntArray(n) { it * m }\n",
        "ArrayConstructorStableSize",
    );
    assert_eq!(
        array_constructor_temporaries(&ir),
        vec!["index", "array", "element index"]
    );
    assert!(!ir.value_names.values().any(|name| name == "it"));

    let ir = lower_single_source(
        "fun f(n: Int): IntArray = IntArray(n + 1) { i -> i * 2 }\n",
        "ArrayConstructorComputedSize",
    );
    assert_eq!(
        array_constructor_temporaries(&ir),
        vec!["index", "value", "array", "element index"]
    );
    assert!(!ir.value_names.values().any(|name| name == "i"));
}

/// A function value that is not a stable read is evaluated once, after the array is allocated, as
/// kotlinc's `asInlinable` temporary is; a stable one is invoked in place.
#[test]
fn array_constructor_function_value_is_held_after_the_array() {
    let ir = lower_single_source(
        "fun make(): (Int) -> String = { \"x\" }\n\
         fun f(n: Int): Array<String> = Array(n, make())\n",
        "ArrayConstructorFunctionValue",
    );
    assert_eq!(
        array_constructor_temporaries(&ir),
        vec!["index", "array", "value", "element index"]
    );

    let ir = lower_single_source(
        "fun f(n: Int, g: (Int) -> String): Array<String> = Array(n, g)\n",
        "ArrayConstructorStableFunctionValue",
    );
    assert_eq!(
        array_constructor_temporaries(&ir),
        vec!["index", "array", "element index"]
    );
}

/// An inline `Array(size) { ... }` initializer lambda is spliced into its loop before local
/// declarations lift, so it leaves no entry in `lifted_functions` and any nested lambda is
/// flattened directly into the enclosing declaration's lifting sequence.
#[test]
fn array_constructor_inline_lambda_flattens_its_lifting_sequence() {
    let ir = lower_single_source(
        "fun f(n: Int): () -> Int { val a = Array(n) { i -> { i + 1 } }; return { a[0]() } }\n",
        "ArrayConstructorFlattenedLifting",
    );
    assert_eq!(ir.lifted_functions.len(), 2);
    assert!(ir
        .lifted_functions
        .values()
        .all(|(_, site)| site.path.len() == 1));
    assert_eq!(ir.lifting_sequences.len(), 1);
    let entries = ir.lifting_sequences.values().next().unwrap();
    assert_eq!(entries.len(), 2);
    assert!(entries.values().all(|entry| entry.scope.is_none()));
}

fn unnamed_variables(ir: &IrFile, body: crate::ir::ExprId) -> Vec<crate::ir::ExprId> {
    crate::ir::value_namespace_expressions(ir, body)
        .into_iter()
        .filter(|expr| {
            matches!(ir.expr(*expr), IrExpr::Variable { init: Some(_), .. })
                && !ir.value_names.contains_key(expr)
        })
        .collect()
}

#[test]
fn constant_compound_index_temporaries_are_folded_with_their_own_lines() {
    let ir = lower_single_source_with_jvm_stdlib(
        "\
const val C = 2
operator fun Array<String>.get(i1: Int, i2: Int) = this[0]
operator fun Array<String>.set(i1: Int, i2: Int, v: String) { this[0] = v }
operator fun Array<String>.get(k: String) = this[0]
operator fun Array<String>.set(k: String, v: String) { this[0] = v }
operator fun Array<String>.get(k: UInt) = this[0]
operator fun Array<String>.set(k: UInt, v: String) { this[0] = v }
operator fun Array<String>.get(k: Any?) = this[0]
operator fun Array<String>.set(k: Any?, v: String) { this[0] = v }

fun folded(s: Array<String>) {
    s[2, -2] += \"K\"
    s[+2, 1 + 1] += \"K\"
    s[C, -C] += \"K\"
    s[\"a\" + \"b\"] += \"K\"
    s[1u + 1u] += \"K\"
    s[(-2L).toInt(), 2] += \"K\"
    s[null] += \"K\"
}

fun multiline(s: Array<String>) {
    s[
        1 + 1,
        -2
    ] += \"K\"
}
",
        "ConstantIndexTemporariesFolded",
    );
    let folded_body = ir
        .functions
        .iter()
        .find(|function| function.name == "folded")
        .and_then(|function| function.body)
        .expect("folded body");
    assert!(
        unnamed_variables(&ir, folded_body).is_empty(),
        "expected all constant index temporaries in `folded` to fold"
    );

    let multiline_body = ir
        .functions
        .iter()
        .find(|function| function.name == "multiline")
        .and_then(|function| function.body)
        .expect("multiline body");
    assert!(
        unnamed_variables(&ir, multiline_body).is_empty(),
        "expected all constant index temporaries in `multiline` to fold"
    );
    let mut lines = Vec::new();
    for expr in crate::ir::value_namespace_expressions(&ir, multiline_body) {
        if let IrExpr::Const(IrConst::Int(value @ (2 | -2))) = ir.expr(expr) {
            lines.push((*value, ir.source_line(expr)));
        }
    }
    assert!(
        lines.iter().any(|(v, line)| *v == 2 && *line == Some(23)),
        "expected constant 2 on line 23, got {lines:?}"
    );
    assert!(
        lines.iter().any(|(v, line)| *v == -2 && *line == Some(24)),
        "expected constant -2 on line 24, got {lines:?}"
    );
}

#[test]
fn non_folding_and_named_locals_keep_their_variables() {
    let ir = lower_single_source_with_jvm_stdlib(
        "\
import kotlin.reflect.KProperty

operator fun String.getValue(thisRef: Any?, prop: KProperty<*>): String = this
operator fun Array<String>.get(i1: Int, i2: Int) = this[0]
operator fun Array<String>.set(i1: Int, i2: Int, v: String) { this[0] = v }

fun bar(): Int = 0

fun keptTemporaries(s: Array<String>, a: IntArray) {
    a[1 / 0]++
    s[(-2) as Int, bar()] += \"K\"
    var m = -2
    s[m, 1] += \"K\"
}

fun namedAndDelegate(): String {
    val x = -2
    val d by \"hello\"
    return d + x
}
",
        "NonFoldingAndNamedKept",
    );
    let kept_body = ir
        .functions
        .iter()
        .find(|function| function.name == "keptTemporaries")
        .and_then(|function| function.body)
        .expect("keptTemporaries body");
    assert_eq!(unnamed_variables(&ir, kept_body).len(), 5);

    let named_body = ir
        .functions
        .iter()
        .find(|function| function.name == "namedAndDelegate")
        .and_then(|function| function.body)
        .expect("namedAndDelegate body");
    assert!(unnamed_variables(&ir, named_body).is_empty());
    assert!(ir.value_names.values().any(|name| name == "x"));
    assert!(ir.value_names.values().any(|name| name == "d$delegate"));
}

fn unnamed_variable_count(ir: &IrFile) -> usize {
    ir.exprs
        .iter()
        .enumerate()
        .filter(|(idx, expression)| {
            matches!(expression, IrExpr::Variable { init: Some(_), .. })
                && !ir.value_names.contains_key(&(*idx as u32))
        })
        .count()
}

#[test]
fn compound_assignment_and_index_constant_operands_materialize_no_temporaries() {
    for (name, body) in [
        (
            "StringRecv",
            "var acc = 0\n\
             var String.sext: Int\n    get() = acc + length\n    set(v) { acc = v }\n\
             fun f() { \"1\".sext += 1 }\n",
        ),
        (
            "LongRecv",
            "var acc = 0L\n\
             var Long.lext: Long\n    get() = acc + this\n    set(v) { acc = v }\n\
             fun f() { 2L.lext -= 1L }\n",
        ),
        (
            "NegIntRecv",
            "var acc = 0\n\
             var Int.iext: Int\n    get() = acc + this\n    set(v) { acc = v }\n\
             fun f() { (-2).iext += 1 }\n",
        ),
        (
            "FoldedIntRecv",
            "var acc = 0\n\
             var Int.iext: Int\n    get() = acc + this\n    set(v) { acc = v }\n\
             fun f() { (1 + 2).iext += 1 }\n",
        ),
        (
            "NegIntIdx",
            "class Box { operator fun get(i: Int): Int = i; operator fun set(i: Int, v: Int) {} }\n\
             fun f(b: Box) { b[-2] += 1 }\n",
        ),
        (
            "FoldedIntIdx",
            "class Box { operator fun get(i: Int): Int = i; operator fun set(i: Int, v: Int) {} }\n\
             fun f(b: Box) { b[1 + 2] += 1 }\n",
        ),
        (
            "StringIdx",
            "class Box { operator fun get(s: String?): Int = 0; operator fun set(s: String?, v: Int) {} }\n\
             fun f(b: Box) { b[\"a\" + \"b\"] += 1 }\n",
        ),
        (
            "NullIdx",
            "class Box { operator fun get(s: String?): Int = 0; operator fun set(s: String?, v: Int) {} }\n\
             fun f(b: Box) { b[null] += 1 }\n",
        ),
        (
            "ConstValIdx",
            "const val C_INT = -2\n\
             class Box { operator fun get(i: Int): Int = i; operator fun set(i: Int, v: Int) {} }\n\
             fun f(b: Box) { b[C_INT] += 1 }\n",
        ),
        (
            "UIntIdx",
            "class Box { operator fun get(u: UInt): Int = 0; operator fun set(u: UInt, v: Int) {} }\n\
             fun f(b: Box) { b[1u] += 1 }\n",
        ),
    ] {
        let ir = lower_single_source_with_jvm_stdlib(body, name);
        assert_eq!(
            unnamed_variable_count(&ir),
            0,
            "{name} should materialize zero temporaries"
        );
    }
}

#[test]
fn non_folding_compound_assignment_and_index_operands_keep_temporaries() {
    for (name, body) in [
        (
            "DivZero",
            "class Box { operator fun get(i: Int): Int = i; operator fun set(i: Int, v: Int) {} }\n\
             fun f(b: Box) { b[1 / 0] += 1 }\n",
        ),
        (
            "NullableCast",
            "var String?.next: Int\n    get() = 0\n    set(_) {}\n\
             fun f() { (null as String?).next += 1 }\n",
        ),
        (
            "Nan",
            "class Box { operator fun get(i: Int): Int = i; operator fun set(i: Int, v: Int) {} }\n\
             fun f(b: Box) { b[(0.0 / 0.0).toInt()] += 1 }\n",
        ),
        (
            "Singleton",
            "object O\n\
             class Box { operator fun get(o: O): Int = 0; operator fun set(o: O, v: Int) {} }\n\
             fun f(b: Box) { b[O] += 1 }\n",
        ),
    ] {
        let ir = lower_single_source_with_jvm_stdlib(body, name);
        assert_eq!(
            unnamed_variable_count(&ir),
            1,
            "{name} should retain its single operand temporary"
        );
    }
}

#[test]
fn folded_constant_index_operand_preserves_its_initializer_source_line() {
    let ir = lower_single_source_with_jvm_stdlib(
        "class Box {\n\
             operator fun get(i: Int): Int = i\n\
             operator fun set(i: Int, v: Int) {}\n\
         }\n\
         fun multiline(b: Box) {\n\
             b[\n\
                 1 + 2\n\
             ] += 5\n\
         }\n",
        "CompoundMultilineConstantLine",
    );
    assert_eq!(unnamed_variable_count(&ir), 0);
    let get_and_set_arg_lines: Vec<Option<u32>> = ir
        .exprs
        .iter()
        .filter_map(|expr| match expr {
            IrExpr::Call { args, .. } => args
                .iter()
                .copied()
                .find(|&arg| matches!(ir.expr(arg), IrExpr::Const(IrConst::Int(3))))
                .map(|arg| ir.source_line(arg)),
            IrExpr::MethodCall { args, .. } => args
                .iter()
                .copied()
                .flatten()
                .find(|&arg| matches!(ir.expr(arg), IrExpr::Const(IrConst::Int(3))))
                .map(|arg| ir.source_line(arg)),
            _ => None,
        })
        .collect();
    assert_eq!(get_and_set_arg_lines, vec![Some(7), Some(7)]);
}

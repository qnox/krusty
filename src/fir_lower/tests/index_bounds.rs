//! Which array accesses of a lowered program [`crate::backend::index_bounds`] proves.

use crate::backend::counted_loops::{
    CountedLoopPolicy, CounterLoopStyle, HeaderInlining, UntilSteps,
};
use crate::backend::index_bounds::prove;
use crate::ir::{Callee, IrExpr, IrIndexCheck, IrIntrinsic};

/// The index checks left to each array read and write of `f`, in source order: `.` where the
/// index is proven inside the array, `!` where the access still checks it.
fn checks(source: &str) -> String {
    let ir = crate::fir_lower::single_source_lowering::lower_and_realize_counted_loops_then(
        source,
        "Loops",
        crate::fir_lower::single_source_lowering::jvm_stdlib_platform(),
        CountedLoopPolicy {
            style: CounterLoopStyle::PreTested,
            inlining: HeaderInlining::None,
            until_steps: UntilSteps::Counted,
        },
        prove,
    );
    let function = ir
        .functions
        .iter()
        .find(|function| function.name == "f")
        .expect("the program declares `f`");
    let mut accesses = crate::ir::value_namespace_expressions(&ir, function.body.expect("a body"));
    accesses.sort_unstable();
    accesses
        .into_iter()
        .filter_map(|expression| match ir.expr(expression) {
            IrExpr::Call { callee, .. } => match &**callee {
                Callee::Intrinsic {
                    operation:
                        IrIntrinsic::ArrayGet { index, .. } | IrIntrinsic::ArraySet { index },
                    ..
                } => Some(*index),
                // A dependency array member left as a call was not proven.
                Callee::External { .. } => None,
                _ => None,
            },
            _ => None,
        })
        .map(|index| match index {
            IrIndexCheck::Proven => '.',
            IrIndexCheck::Required => '!',
        })
        .collect()
}

/// The number of accesses of `f` proven inside their arrays.
fn proven(source: &str) -> usize {
    checks(source).matches('.').count()
}

#[test]
fn a_loop_over_the_array_s_own_indices_proves_them() {
    for header in [
        "for (i in 0 until a.size)",
        "for (i in 0..<a.size)",
        "for (i in 0..a.size - 1)",
        "for (i in a.indices)",
        "for (i in a.size - 1 downTo 0)",
    ] {
        let source =
            format!("fun f(a: IntArray): Int {{ var s = 0; {header} s += a[i]; return s }}");
        assert_eq!(proven(&source), 1, "{header}");
    }
}

#[test]
fn a_counter_compared_with_the_size_is_inside_until_it_moves() {
    assert_eq!(
        proven("fun f(a: IntArray) { var k = 0; while (k < a.size) { a[k] = k; k++ } }"),
        1
    );
    assert_eq!(
        proven("fun f(a: IntArray) { var k = 0; while (k < a.size) { k++; a[k] = k } }"),
        0
    );
    // Starting below zero, the first access is outside.
    assert_eq!(
        proven("fun f(a: IntArray) { var k = -1; while (k < a.size) { a[k] = k; k++ } }"),
        0
    );
}

#[test]
fn an_array_allocated_from_the_bound_holds_it() {
    assert_eq!(
        proven(
            "fun f(n: Int): Int {
                 val seen = BooleanArray(n + 1)
                 var c = 0
                 for (i in 2..n) {
                     if (!seen[i]) {
                         c++
                         var j = i.toLong() * i
                         while (j <= n) { seen[j.toInt()] = true; j += i }
                     }
                 }
                 return c
             }"
        ),
        2
    );
}

#[test]
fn a_bound_that_may_wrap_proves_nothing() {
    // `n * n` can wrap to a short array, and `a.size + 1` is past the end.
    assert_eq!(
        proven(
            "fun f(n: Int) {
                 val a = IntArray(n * n)
                 for (i in 0 until n) a[i] = 0
             }"
        ),
        0
    );
    assert_eq!(
        proven("fun f(a: IntArray) { for (i in 0..a.size) a[i] = 0 }"),
        0
    );
    // `k + 2` wraps past `Int.MAX_VALUE`, and the wrapped counter passes the condition.
    assert_eq!(
        proven(
            "fun f(a: IntArray, n: Int) {
                 var k = 0
                 while (k < n) { if (k < a.size) a[k] = 0; k += 2 }
             }"
        ),
        0
    );
}

#[test]
fn a_bound_the_array_is_not_related_to_leaves_the_check() {
    assert_eq!(
        proven("fun f(a: IntArray, n: Int) { for (i in 0 until n) a[i] = 0 }"),
        0
    );
    assert_eq!(
        proven("fun f(a: IntArray, b: IntArray) { for (i in a.indices) b[i] = a[i] }"),
        1
    );
}

#[test]
fn replacing_the_array_in_the_loop_ends_what_was_known_of_it() {
    assert_eq!(
        proven(
            "fun f(first: IntArray, m: Int) {
                 var a = first
                 var k = 0
                 while (k < a.size) { a = IntArray(m); a[k] = 0; k++ }
             }"
        ),
        0
    );
    // The bound was read from the array that was replaced.
    assert_eq!(
        proven(
            "fun f(first: IntArray) {
                 var a = first
                 val n = a.size
                 a = IntArray(1)
                 for (i in 0 until n) a[i] = 0
             }"
        ),
        0
    );
}

#[test]
fn conditions_and_jumps_decide_what_holds() {
    assert_eq!(
        proven(
            "fun f(a: IntArray) {
                 var k = 0
                 while (true) { if (k >= a.size) break; a[k] = 0; k++ }
             }"
        ),
        1
    );
    assert_eq!(
        proven(
            "fun f(a: IntArray, i: Int) {
                 var k = 0
                 while (k < 10) { if (i >= 0 && i < a.size) a[i] = 0; k++ }
             }"
        ),
        1
    );
    assert_eq!(
        proven(
            "fun f(a: IntArray, i: Int) {
                 var k = 0
                 while (k < 10) { if (i >= 0 || i < a.size) a[i] = 0; k++ }
             }"
        ),
        0
    );
    assert_eq!(
        proven(
            "fun f(a: IntArray, skip: Boolean) {
                 var k = 0
                 do { if (skip) { k++; continue }; if (k < a.size) a[k] = 0; k++ } while (k < a.size)
             }"
        ),
        1
    );
}

#[test]
fn an_outer_loop_s_bound_holds_in_the_inner_one() {
    assert_eq!(
        proven(
            "fun f(a: IntArray) {
                 for (i in a.indices) {
                     var j = 0
                     while (j <= i) { a[j] += a[i]; j++ }
                 }
             }"
        ),
        3
    );
}

#[test]
fn a_jump_in_a_condition_leaves_or_restarts_its_loop() {
    // The `break` leaves with nothing said about `i`, whatever the condition's other edge says.
    assert_eq!(
        proven(
            "fun f(a: IntArray, i: Int, stop: Boolean) { if (i < 0) return; \
             do {} while (if (stop) break else i >= a.size); a[i] = 1 }"
        ),
        0
    );
    // The `continue` starts the condition over after it moved `i` to the size.
    assert_eq!(
        proven(
            "fun f(a: IntArray) { if (a.size == 0) return; var i = 0; var first = true; \
             do { i = 0 } while (if (first) { first = false; i = a.size; continue } else false); \
             a[i] = 1 }"
        ),
        0
    );
    // A `return` leaves the function, so only the edge that answers reaches the access.
    assert_eq!(
        proven(
            "fun f(a: IntArray, i: Int, stop: Boolean) { if (i < 0) return; \
             do {} while (if (stop) { return } else i >= a.size); a[i] = 1 }"
        ),
        1
    );
}

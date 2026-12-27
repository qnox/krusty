//! `a == b` proves `a` non-null where the equality holds when `b` has a non-null type, and proves
//! nothing when `b` may be null (kotlinc rejects the dereference there).

use super::common;
use super::diagnostics_parity_support::expected_unsafe_call;

fn diags(src: &str) -> Vec<String> {
    let stdlib = common::stdlib_jar();
    let jdk = common::jdk_modules();
    common::front_end_diagnostics(src, &[stdlib], Some(jdk.as_path()))
}

#[test]
fn equality_with_non_null_operand_smart_casts_the_other_side() {
    const SRC: &str = "class Box(val text: String?)\n\
fun String?.same(other: String): Int = if (this == other) length else -1\n\
fun local(a: String?, b: String): Int = if (a == b) a.length else -1\n\
fun reversed(a: String?, b: String): Int = if (b == a) a.length else -1\n\
fun property(box: Box, b: String): Int = if (box.text == b) box.text.length else -1\n";
    assert_eq!(diags(SRC), Vec::<String>::new());
}

#[test]
fn equality_with_nullable_operand_proves_nothing() {
    const SRC: &str = "fun local(a: String?, b: String?): Int = if (a == b) a.length else -1\n";
    assert_eq!(diags(SRC), vec![expected_unsafe_call("String?")]);
}

#[test]
fn inequality_does_not_smart_cast_the_then_branch() {
    const SRC: &str = "fun local(a: String?, b: String): Int = if (a != b) a.length else -1\n";
    assert_eq!(diags(SRC), vec![expected_unsafe_call("String?")]);
}

#[test]
fn an_identity_comparison_narrows_only_a_stable_operand_of_a_non_null_pair() {
    const SRC: &str = "\
fun f(a: Any?, b: String?) { if (a === b) a?.length }
class M { var m: Any = 1; fun t(s: String) { if (m === s) m.length } }
fun h(a: Any, b: String) { if (a == b) a.length }
var top: Any = 1
fun u(s: String) { if (s === top) top.length }
";
    let sources = [("Main.kt", SRC)];
    let reference_args = common::language_directives::kotlinc_args(SRC);
    assert_eq!(
        common::reference_error_blocks(&sources, &reference_args),
        [
            "Main.kt:1:46: unresolved reference 'length' on receiver of type 'Any'.",
            "Main.kt:2:59: smart cast to 'String' is impossible, because 'm' is a mutable property that could be mutated concurrently.",
            "Main.kt:3:42: unresolved reference 'length' on receiver of type 'Any'.",
            "Main.kt:5:35: smart cast to 'String' is impossible, because 'top' is a mutable property that could be mutated concurrently.",
        ]
    );
    common::assert_error_blocks_match_kotlinc(&sources, &reference_args);
}

/// An identity comparison with another parameterization of the operand's own class keeps the
/// operand's type arguments first, so a generic call still infers them.
#[test]
fn an_identity_proof_of_another_parameterization_keeps_the_declared_arguments() {
    const SRC: &str = "\
interface Slice<V>
interface A
interface B : A
interface C : A
fun <Y> bar(w: Slice<Y>): Y? = null
fun <T> id(x: T): T = x
fun take(a: Slice<A>) {}
fun <X> direct(s: Slice<X>, o: Slice<A>): X? { if (s === o) return bar(s); return null }
fun <X> nested(s: Slice<X>, o: Slice<A>): X? { if (s === o) return id(bar(s)); return null }
fun <X> either(s: Slice<X>, b: Slice<B>, c: Slice<C>): X? {
    if (s === b || s === c) return bar(s)
    return null
}
fun <X> proven(s: Slice<X>, o: Slice<A>) {
    if (s === o) {
        take(s)
        val t: Slice<A> = s
    }
}
";
    let sources = [("Main.kt", SRC)];
    let reference_args = common::language_directives::kotlinc_args(SRC);
    assert_eq!(
        common::reference_error_blocks(&sources, &reference_args),
        Vec::<String>::new()
    );
    common::assert_error_blocks_match_kotlinc(&sources, &reference_args);
}

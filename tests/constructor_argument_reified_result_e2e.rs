//! What uninferred nested calls passed as generic constructor arguments report.

use super::common;

/// When neither the outer constructor nor the nested generic call constrains its type parameter,
/// both stay uninferred and report `CANNOT_INFER_PARAMETER_TYPE` at each callee like kotlinc.
#[test]
fn uninferred_nested_call_in_generic_constructor_argument_stays_uninferred() {
    let sources = [(
        "UninferredConstructorArg.kt",
        r#"inline fun <reified T : Any> Any?.cast(): T = this as T
fun <T> un(x: Any?): T = TODO()
class P<T>(val x: T)
class N<T : Number>(val p: P<T>)
class O<T>(val p: P<T>)

fun main() { val d = N(1.cast()) }
fun g() { val e = O(1.cast()) }
fun h() { val e = O(un(1)) }
"#,
    )];
    let reference_args = common::language_directives::kotlinc_args(sources[0].1);
    assert_eq!(
        common::reference_error_blocks(&sources, &reference_args),
        [
            "UninferredConstructorArg.kt:7:22: cannot infer type for type parameter 'T'. Specify it explicitly.",
            "UninferredConstructorArg.kt:7:26: cannot infer type for type parameter 'T'. Specify it explicitly.",
            "UninferredConstructorArg.kt:8:19: cannot infer type for type parameter 'T'. Specify it explicitly.",
            "UninferredConstructorArg.kt:8:23: cannot infer type for type parameter 'T'. Specify it explicitly.",
            "UninferredConstructorArg.kt:9:19: cannot infer type for type parameter 'T'. Specify it explicitly.",
            "UninferredConstructorArg.kt:9:21: cannot infer type for type parameter 'T'. Specify it explicitly.",
        ]
    );
    common::assert_error_blocks_match_kotlinc(&sources, &reference_args);
}

/// An unconstrained direct constructor formal incorporates its declared non-`Any?` upper bound
/// into the nested producer (`ListData<T : Item>(list())`), whereas a formal wrapped inside another
/// constructed type (`Bar<U : I>(materializeFoo())`) stays uninferred like kotlinc.
#[test]
fn outer_upper_bound_incorporation_matches_kotlinc_for_direct_vs_wrapped_constructor_formals() {
    let sources = [(
        "BoundIncorporation.kt",
        r#"interface Item
class FlagData(val value: Boolean)
class ListData<T : Item>(val list: List<T>)
fun <T> list(vararg items: T): List<T> = TODO()
fun ok() = if (true) ListData(list()) else FlagData(true)

interface I
interface Inv<P>
interface Out<out T>
class Bar<U : I>(val x: Inv<Out<U>>)
fun <T> materializeFoo(): Inv<T> = TODO()
fun err() { Bar(materializeFoo()) }
"#,
    )];
    let reference_args = common::language_directives::kotlinc_args(sources[0].1);
    assert_eq!(
        common::reference_error_blocks(&sources, &reference_args),
        [
            "BoundIncorporation.kt:12:13: cannot infer type for type parameter 'U'. Specify it explicitly.",
            "BoundIncorporation.kt:12:17: cannot infer type for type parameter 'T'. Specify it explicitly.",
        ]
    );
    common::assert_error_blocks_match_kotlinc(&sources, &reference_args);
}

//! Differential bytecode checks for `tailrec` loop-step temporary typing across anonymous
//! object defaults, subtype constructors/calls, primitive/value-class boxing, chained defaults,
//! and narrowed arguments.

use super::common;

const TAILREC_STEP_TEMPORARY_SOURCE: &str = r#"
interface IFoo {
    fun foo(): String
}

open class Base {
    open fun foo(): String = "B"
}

class Sub : Base() {
    override fun foo(): String = "OK"
}

@JvmInline
value class V(val x: Int)

fun makeSub(): Sub = Sub()
fun makeInt(): Int = 42
fun takeNullable(x: Int?): Int = x ?: 0

tailrec fun defaultAnon(
    fake: Int,
    x: IFoo = object : IFoo {
        override fun foo(): String = "OK"
    }
): String = if (fake == 0) defaultAnon(1) else x.foo()

tailrec fun explicitAnon(fake: Int, x: IFoo): String =
    if (fake == 0) explicitAnon(1, object : IFoo { override fun foo() = "OK" }) else x.foo()

tailrec fun defaultSub(fake: Int, x: Base = Sub()): String =
    if (fake == 0) defaultSub(1) else x.foo()

tailrec fun explicitSub(fake: Int, x: Base): String =
    if (fake == 0) explicitSub(1, makeSub()) else x.foo()

tailrec fun defaultBoxed(fake: Int, x: Int? = fake + 1): Int =
    if (fake == 0) defaultBoxed(1) else x!!

tailrec fun explicitBoxed(fake: Int, x: Int?): Int =
    if (fake == 0) explicitBoxed(1, makeInt()) else x!!

tailrec fun chainedSub(
    fake: Int,
    a: IFoo = object : IFoo {
        override fun foo(): String = "OK"
    },
    b: String = a.foo()
): String = if (fake == 0) chainedSub(1) else b

tailrec fun chainedNullableCall(
    fake: Int,
    a: Int? = fake + 1,
    b: Int = takeNullable(a)
): Int = if (fake == 0) chainedNullableCall(1) else b

tailrec fun defaultValClass(fake: Int, v: Any = V(fake + 1)): Any =
    if (fake == 0) defaultValClass(1) else v

tailrec fun narrowedArg(fake: Int, a: Any, s: String): String {
    if (fake == 0 && a is String) {
        return narrowedArg(1, "next", a)
    }
    return s
}

fun box(): String =
    defaultAnon(0) + explicitAnon(0, SubWrapper) + defaultSub(0) + explicitSub(0, Sub()) +
        defaultBoxed(0) + explicitBoxed(0, 1) + chainedSub(0) + chainedNullableCall(0) +
        defaultValClass(0) + narrowedArg(0, "OK", "")

private object SubWrapper : IFoo {
    override fun foo(): String = "W"
}
"#;

#[test]
fn tailrec_step_temporary_types_match_kotlinc_bytecode() {
    let report = common::classes_against_kotlinc_module(&[(
        "TailrecStepTemporaryTypes.kt",
        TAILREC_STEP_TEMPORARY_SOURCE,
    )]);
    assert_eq!(report.differences(), Vec::<String>::new());
}

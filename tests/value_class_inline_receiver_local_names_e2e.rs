//! IR-inlined `@JvmInline value class` members and property accessors spell their receiver
//! debug locals as `arg0$iv` (and `arg0$iv$iv` when nested) rather than `this_$iv`, while nested
//! ordinary-class inline calls preserve `this_$iv$iv`.

use super::common;

const SOURCE: &str = r#"
var sink: Int = 0

@JvmInline
value class Box(val v: Int) {
    inline val p: Int
        get() = v + 1

    inline var q: Int
        get() = v + 2
        set(value) {
            sink = v + value
        }

    inline fun f(block: (Int) -> Int): Int = block(v)

    inline fun String.ext(block: (Int) -> Int): Int = block(v + length)

    inline fun nested(block: (Int) -> Int): Int = p + f(block)

    inline fun callNormal(n: Normal): Int = n.p

    inline fun withDefault(x: Int = 1): Int = v + x
}

fun Box.copyPlus(): Int = p + q

@JvmInline
value class GBox<T>(val v: T) {
    inline val p: T
        get() = v
}

class Normal(val v: Int) {
    inline val p: Int
        get() = v + 1

    inline fun callBox(b: Box): Int = b.p
}

fun box(): String {
    val b = Box(10)
    val a = b.p
    val c = b.q
    b.q = 5
    val d = b.f { it + 1 }
    val e = with(b) { "hi".ext { it + 2 } }
    val h = b.nested { it + 3 }
    val g = GBox("OK").p
    val n = Normal(3)
    val cn = b.callNormal(n)
    val cb = n.callBox(b)
    val cp = b.copyPlus()
    val wd = b.withDefault()
    val sum = a + c + d + e + h + cn + cb + cp + wd + sink
    if (g != "OK" || sum != 136) {
        return "FAIL: $g/$sum"
    }
    return "OK"
}
"#;

#[test]
fn value_class_inline_receiver_local_names_match_kotlinc_bytecode() {
    for class in [
        "ValueClassInlineReceiverLocalNamesKt",
        "Box",
        "GBox",
        "Normal",
    ] {
        common::byte_diff_against_kotlinc_cp(
            "ValueClassInlineReceiverLocalNames",
            SOURCE,
            class,
            &[common::stdlib_jar()],
        )
        .expect("reference kotlinc is provisioned")
        .unwrap_or_else(|error| panic!("{class}: {error}"));
    }
    common::expect_box_same_as_kotlinc(SOURCE, "ValueClassInlineReceiverLocalNames");
}

// WITH_STDLIB
// MODULE: lib
package fixture

OPTIONAL_JVM_INLINE_ANNOTATION
value class SessionId(val raw: String)

class Recorder<T1, T2, R>(
    val flag: Boolean,
    val block: (T1, T2) -> R,
)

inline fun <reified T1, reified T2, reified R> recordLambda(
    flag: Boolean = false,
    noinline block: (T1, T2) -> R,
): Recorder<T1, T2, R> = Recorder(flag, block)

inline fun <T, R> passThrough(value: T, block: (T) -> R): R = block(value)

fun invokeDeferred(fn: () -> String): String = fn()

inline fun wrapCross(
    flag: Boolean = false,
    crossinline block: () -> String,
): String {
    val tag = if (flag) "T" else "F"
    return invokeDeferred { tag + ":" + block() }
}

class Host(val label: String) {
    inline fun SessionId.formatWith(
        upper: Boolean = false,
        noinline block: (SessionId, String) -> Int,
    ): String {
        val rendered = if (upper) label.uppercase() else label
        return (if (upper) "U:" else "L:") + block(this, rendered)
    }
}

// MODULE: main(lib)
package fixture

fun failNow(msg: String): Nothing = throw IllegalStateException(msg)

fun combineIds(id: SessionId, label: String): String = id.raw + "#" + label

fun makeValue(x: String): String = x

fun box(): String {
    val explicit = recordLambda<SessionId, String, Int>(true) { id, s -> id.raw.length + s.length }
    val explicitResult = explicit.block(SessionId("ab"), "cde")
    if (!explicit.flag || explicitResult != 5) return "FAIL explicit"

    val defaulted = recordLambda<SessionId, String, Int> { id, s -> id.raw.length * 10 + s.length }
    val defaultedResult = defaulted.block(SessionId("ab"), "c")
    if (defaulted.flag || defaultedResult != 21) return "FAIL defaulted"

    val nothingExplicit = recordLambda<SessionId, String, Int>(false) { id, s ->
        failNow(id.raw + ":" + s)
    }
    val err1 = try {
        nothingExplicit.block(SessionId("s1"), "k1")
        "no-throw"
    } catch (e: IllegalStateException) {
        e.message
    }
    if (err1 != "s1:k1") return "FAIL nothingExplicit=$err1"

    val nothingDefaulted = recordLambda<SessionId, String, Int> { id, s ->
        failNow(id.raw + ";" + s)
    }
    val err2 = try {
        nothingDefaulted.block(SessionId("s2"), "k2")
        "no-throw"
    } catch (e: IllegalStateException) {
        e.message
    }
    if (err2 != "s2;k2") return "FAIL nothingDefaulted=$err2"

    val refRec = recordLambda<SessionId, String, String>(block = ::combineIds)
    val refRes = refRec.block(SessionId("u"), "ok")
    if (refRec.flag || refRes != "u#ok") return "FAIL ref=$refRes"

    val genericVal = passThrough<((SessionId) -> String), String>({ id -> id.raw + "!" }) { fn ->
        fn(SessionId("hi"))
    }
    if (genericVal != "hi!") return "FAIL genericVal=$genericVal"

    val cross1 = wrapCross(true) { makeValue("one") + "+" + invokeDeferred { "nested1" } }
    if (cross1 != "T:one+nested1") return "FAIL cross1=$cross1"

    val cross2 = wrapCross { invokeDeferred { "nested2" } }
    if (cross2 != "F:nested2") return "FAIL cross2=$cross2"

    val host = Host("ab")
    val memberExtRes = with(host) {
        SessionId("xyz").formatWith { id, label -> id.raw.length + label.length }
    }
    if (memberExtRes != "L:5") return "FAIL memberExtRes=$memberExtRes"

    return "OK"
}

// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: `@JvmStatic` and `@JvmOverloads` static bridges and `Class<T>` literals exist
// only on the JVM.
// WITH_STDLIB
// MODULE: lib
// FILE: Lib.kt
package fixture

import kotlin.coroutines.Continuation
import kotlin.coroutines.CoroutineContext
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

@JvmInline
value class Tag(val raw: String)

enum class Kind { A, B }

object Obj {
    @JvmStatic
    fun basic(a: String, b: String = "def"): String = "$a:$b"

    @JvmStatic
    @JvmOverloads
    fun <T : Enum<T>> enumField(name: String, cls: Class<T>, desc: String? = null): String =
        "$name:${cls.simpleName}:${desc ?: "none"}"

    @JvmStatic
    fun String.ext(a: String = "edef"): String = "$this:$a"

    @JvmStatic
    inline fun inl(a: String = "idef", block: (String) -> String): String = block(a)

    @JvmStatic
    fun takesVal(v: Tag, b: String = "vdef"): String = "${v.raw}:$b"

    @JvmStatic
    suspend fun susp(a: String, b: String = "sdef"): String = "$a:$b"
}

fun runSuspend(block: suspend () -> String): String {
    var result = ""
    block.startCoroutine(
        object : Continuation<String> {
            override val context: CoroutineContext get() = EmptyCoroutineContext

            override fun resumeWith(res: Result<String>) {
                result = res.getOrThrow()
            }
        }
    )
    return result
}

// MODULE: main(lib)
// FILE: Main.kt
package fixture

var sideCount = 0

fun nextObj(): Obj {
    sideCount += 1
    return Obj
}

fun box(): String {
    val a = Obj.basic("x")
    val b = nextObj().basic("y")
    val c = nextObj().basic("z", "w")
    val d = Obj.enumField("f1", Kind::class.java)
    val e = nextObj().enumField("f2", Kind::class.java, "d2")
    val f = with(Obj) { "r1".ext() }
    val g = with(nextObj()) { "r2".ext() }
    val h = Obj.inl { "in:$it" }
    val i = Obj.takesVal(Tag("t"))
    val j = runSuspend { Obj.susp("sa") }
    val local = Obj
    val k = local.basic("l")
    val l = local.basic("m", "n")
    if (sideCount != 4) return "FAIL sideCount=$sideCount"
    val actual = "$a|$b|$c|$d|$e|$f|$g|$h|$i|$j|$k|$l"
    val expected = "x:def|y:def|z:w|f1:Kind:none|f2:Kind:d2|r1:edef|r2:edef|in:idef|t:vdef|sa:sdef|l:def|m:n"
    return if (actual == expected) "OK" else "FAIL $actual"
}

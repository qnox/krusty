// FILE: helper.kt
package helper

fun pick(s: String): String = "s:$s"
fun pick(n: Int): String = "i:$n"

fun nullableStr(): String? = "ok"
fun nullableInt(): Int? = 42

class Source {
    fun getStr(): String? = "src"
    fun getInt(): Int? = 9
}

class Host {
    companion object {
        fun pick(s: String): String = "cs:$s"
        fun pick(n: Int): String = "ci:$n"
    }
}

// FILE: main.kt
val topPkgStr = helper.pick(helper.nullableStr()!!)
val topPkgInt = helper.pick(helper.nullableInt()!!)
fun exprPkgStr() = helper.pick(helper.nullableStr()!!)
fun exprPkgInt(src: helper.Source) = helper.pick(src.getInt()!!)
val topCompStr = helper.Host.pick(helper.nullableStr()!!)

class User(private val src: helper.Source) {
    private fun load() = helper.pick(src.getStr()!!)
    fun read() = load()
}

fun box(): String {
    if (topPkgStr != "s:ok") return "topPkgStr: $topPkgStr"
    if (topPkgInt != "i:42") return "topPkgInt: $topPkgInt"
    if (exprPkgStr() != "s:ok") return "exprPkgStr: ${exprPkgStr()}"
    val src = helper.Source()
    if (exprPkgInt(src) != "i:9") return "exprPkgInt: ${exprPkgInt(src)}"
    if (topCompStr != "cs:ok") return "topCompStr: $topCompStr"
    val user = User(src)
    if (user.read() != "s:src") return "user: ${user.read()}"
    return "OK"
}

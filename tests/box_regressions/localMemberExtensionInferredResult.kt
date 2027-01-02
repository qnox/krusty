class Wrapper<T>(val v: T)

fun box(): String {
    class M<T>(val x: T) {
        fun String.tail(n: Int = 1) = substring(n)
        fun T.pair() = "$this$x"
        fun Int.shift(v: Int) = this + v
        infix fun String.join(o: String) = this + o
        operator fun String.invoke() = "[$this]"
        fun use(t: T) = "ab".tail() + t.pair() + 1.shift(2) + ("c" join "d") + "e"() + with("fg") { tail() }
    }
    class DelHost {
        operator fun Wrapper<String>.getValue(t: Any?, p: Any?) = v
        fun delegated(): String {
            val d by Wrapper("del")
            return d
        }
    }
    class OuterLocal {
        fun String.beforeInner() = "b:$this"
        inner class In {
            fun go() = "i".beforeInner() + "|" + "j".afterInner()
        }
        fun String.afterInner() = "a:$this"
    }
    class N {
        fun use() = "q".later()
        fun String.later() = this + early()
        fun early() = "!"
    }
    val o = object {
        fun String.up() = uppercase()
        val r = "z".up()
    }
    val result = M("x").use("t") + N().use() + o.r + with(M(1)) { "hi".tail() + (::use)(5) } +
        DelHost().delegated() + OuterLocal().In().go()
    return if (result == "btx3cd[e]gq!Zib513cd[e]gdelb:i|a:j") "OK" else result
}

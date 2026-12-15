inline fun myRun(f: () -> String): String = f()
fun take(f: () -> String): String = f()

fun box(): String {
    var x = 0
    val a = ({
        fun loc() = "a"
        loc() + take { "b" }
    })()
    val b = take { "c" }
    val c = myRun { "d" }
    val d = ({
        fun loc() = "e"
        loc()
    })()
    val e = ({
        val g = { "f" }
        g() + take { "g" }
    })()
    val result = a + b + c + d + e
    return if (result == "abcdefg") "OK" else result
}

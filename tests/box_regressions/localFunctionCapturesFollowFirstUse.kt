// A lifted local function takes the values its body reads first, then those of the closures it
// includes, a local class it constructs among them.
fun <T> constructed(xx: T): T {
    var a = 0
    class A {
        val b = 0

        fun id(x: T): T {
            a = b
            return x
        }
    }

    fun local2(): T = A().id(xx)
    return local2()
}

fun direct(s: String, n: Int): String {
    fun f(): String = "" + n + s
    return f()
}

fun called(s: String, n: Int): String {
    fun g() = s

    fun f(): String = g() + n
    return f()
}

fun recursive(s: String, n: Int): String {
    var t = ""

    fun f(k: Int): String {
        if (k > 0) return f(k - 1)
        t = s
        return t + n
    }
    return f(n)
}

fun mutual(s: String, n: Int): String {
    fun a(k: Int): String {
        fun b(j: Int): String = if (j > 0) a(j - 1) else "$n"
        return if (k > 0) b(k - 1) else s
    }
    return a(n)
}

fun box(): String {
    val result = constructed("OK") + direct("a", 1) + called("b", 2) + recursive("c", 3) + mutual("d", 4)
    return if (result == "OK1ab2c3d") "OK" else result
}

// WITH_STDLIB
fun make(x: String): String {
    class Local {
        fun foo(s: String = x): String = s + "!"
        fun bar(n: Int = x.length, t: String = foo()): String = t + n
    }
    return Local().foo() + Local().bar()
}
fun box(): String = if (make("ab") == "ab!ab!2") "OK" else make("ab")

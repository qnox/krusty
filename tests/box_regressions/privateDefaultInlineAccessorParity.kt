private fun topFoo(x: String = "O") = x
private inline fun topBar() = topFoo()
internal inline fun topBaz() = topBar()

private fun String.extFoo(x: String = "K") = this + x
internal inline fun extBar() = "".extFoo()

class DefaultMemberHost {
    private fun memberFoo(x: String = "OK") = x
    internal inline fun memberBar() = memberFoo()
}

fun box(): String {
    val a = topBaz()
    val b = extBar()
    val c = DefaultMemberHost().memberBar()
    return if (a == "O" && b == "K" && c == "OK") c else "$a|$b|$c"
}

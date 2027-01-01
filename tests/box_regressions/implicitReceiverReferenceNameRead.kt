class A {
    fun hello() = ""
    fun plain() = ::hello.name
    fun inLambda(): () -> String = { ::hello.name }
    fun rec(): String = ::rec.name
}
fun box(): String {
    var state = 0
    val a = with(state++) {
        ::toString.name
        ::toString.name
    }
    A().inLambda()()
    return if (a + A().plain() + A().rec() == "toStringhellorec" && state == 1) "OK" else "fail"
}

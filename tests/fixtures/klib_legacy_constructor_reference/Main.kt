import fixture.constructorref.mapped

fun main() {
    check(mapped(null) == null)
    val first = mapped(5)!!
    val second = mapped(7)!!
    check(first.value == 5)
    check(second.value == 7)
    check(first !== second)
    println("OK")
}

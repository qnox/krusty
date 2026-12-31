import fixture.destructuring.combine

fun main() {
    check(combine(Pair(3, "x")) == "x3")
    check(combine(Pair(-1, "")) == "-1")
    println("OK")
}

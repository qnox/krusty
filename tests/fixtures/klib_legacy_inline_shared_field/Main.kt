import fixture.inlinesharedfield.accumulate

fun main() {
    check(accumulate(1) == 7)
    check(accumulate(-9) == -3)
    println("OK")
}

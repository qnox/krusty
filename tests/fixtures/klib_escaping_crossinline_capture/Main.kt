import fixture.crossinlinecapture.plusOne

fun main() {
    val first = plusOne(10)
    val second = plusOne(20)
    check(second() == 21)
    check(first() == 11)
    check(first() == 11)
    println("OK")
}

import fixture.inheritedinline.early
import fixture.inheritedinline.select

fun main() {
    check(select(5, 5) == 6)
    check(select(10, 0) == 21)
    check(select(2, 5) == 0)
    check(early(8) == 109)
    println("OK")
}

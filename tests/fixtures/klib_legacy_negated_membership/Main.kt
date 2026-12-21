import fixture.membership.outside

fun main() {
    check(!outside(11L, 10L, 12L))
    check(!outside(10L, 10L, 12L))
    check(!outside(12L, 10L, 12L))
    check(outside(9L, 10L, 12L))
    check(outside(13L, 10L, 12L))
    check(outside(11L, 12L, 10L))
    println("OK")
}

import fixture.loopguard.Link

fun main() {
    val first = Link(false)
    val second = Link(true)
    val third = Link(true)
    val fourth = Link(false)
    second.previous = first
    third.previous = second
    fourth.previous = third

    check(first.firstAliveBefore() == null)
    check(second.firstAliveBefore() === first)
    check(fourth.firstAliveBefore() === first)
    second.previous = null
    check(fourth.firstAliveBefore() == null)
    println("OK")
}

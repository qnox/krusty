import fixture.inheritedbound.Counter
import fixture.inheritedbound.Queue

fun main() {
    val first = Queue()
    val second = Queue()
    val callback = first.callback
    callback()
    second.callback()
    callback()
    check(first.count == 2)
    check(second.count == 1)

    val base = Counter()
    base.sameClassCallback()()
    check(base.count == 1)
    println("OK")
}

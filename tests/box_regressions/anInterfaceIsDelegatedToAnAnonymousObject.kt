// A class delegates an interface to an object written in its delegation clause. The members that
// object declares are known only once its body is checked, and the forwarders enter them.

interface Named<E> {
    val first: E
    var second: E
    fun next(): E
    fun same(value: E): E
    val fixed: String
        get() = "fixed"
}

object Single : Named<Int> by object : Named<Int> {
    override val first = 2
    override var second = 3
    override fun next() = first + second
    override fun same(value: Int) = value
}

class Seeded(seed: Int) : Named<Int> by object : Named<Int> {
    override val first = seed
    override var second = seed * 2
    override fun next() = first + second
    override fun same(value: Int) = value + seed
    override val fixed = "seeded"
}

class Texts : Named<String> by object : Named<String> {
    override val first get() = "a"
    override var second = "b"
    override fun next() = first + second
    override fun same(value: String) = value
}

fun box(): String {
    val single: Named<Int> = Single
    single.second = 10
    if (single.next() + Single.same(1) + Single.first != 15) return "single: ${single.next()}"
    if (single.fixed != "fixed") return "fixed: ${single.fixed}"
    val seeded = Seeded(4)
    seeded.second += 1
    if (seeded.next() + seeded.same(1) + seeded.first != 22) return "seeded: ${seeded.next()}"
    if (seeded.fixed != "seeded") return "seeded: ${seeded.fixed}"
    if (Texts().next() + Texts().same("c") != "abc") return "texts: ${Texts().next()}"
    class Local(private val base: Int) : Named<Int> {
        override val first get() = base
        override var second = 1
        override fun next() = base + second
        override fun same(value: Int) = value
    }
    val local = object : Named<Int> by Local(6) {}
    return if (local.next() + local.same(1) + local.first == 14) "OK" else "local: ${local.next()}"
}

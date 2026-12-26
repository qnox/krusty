package nested

annotation class Leaf()

annotation class Mid(val leaf: Leaf = Leaf())

annotation class Top(val mid: Mid = Mid())

annotation class OnlyDefaultInner(val s: String = "a")

annotation class OnlyDefaultOuter(val inn: OnlyDefaultInner = OnlyDefaultInner("x"))

fun wrapOnly(inn: OnlyDefaultInner): OnlyDefaultOuter = OnlyDefaultOuter(inn)

annotation class Inner(val v: String)

annotation class Outer(
    val ints: IntArray = intArrayOf(),
    val inn: Inner = Inner("x"),
)

fun box(): String {
    val outer = Outer(intArrayOf(1), Inner("qq"))
    if (outer.ints.size != 1 || outer.ints[0] != 1 || outer.inn.v != "qq") return "Fail outer"
    val top = Top()
    if (top.mid.leaf != Leaf()) return "Fail top"
    return "OK"
}

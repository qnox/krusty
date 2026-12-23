annotation class Leaf(val tag: String = "leaf")

annotation class Branch(val leaf: Leaf = Leaf(), val count: Int = 7)

annotation class Outer(val branch: Branch = Branch(count = 9))

annotation class Unused(val leaf: Leaf = Leaf("unused"))

fun buildExplicit(): Branch = Branch(Leaf("explicit"), 3)

fun buildDefaulted(): Outer = Outer()

fun box(): String {
    val explicit = buildExplicit()
    if (explicit.leaf.tag != "explicit" || explicit.count != 3) return "fail1"
    val outer = buildDefaulted()
    if (outer.branch.leaf.tag != "leaf" || outer.branch.count != 9) return "fail2"
    if (outer.branch != Branch(Leaf("leaf"), 9)) return "fail3"
    return "OK"
}

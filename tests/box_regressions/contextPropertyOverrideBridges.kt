// LANGUAGE: +ContextParameters
abstract class Base<T, R, V> {
    context(_: T)
    abstract val plainVal: Int?

    context(c: T)
    abstract var plainVar: V

    context(_: T)
    abstract val R.extVal: Int?

    context(ctx: T)
    abstract var R.extVar: V

    context(_: T)
    abstract var String.sameExtVar: Int
}

class Child : Base<String, CharSequence, Int>() {
    private var plainBacking: Int = 2
    private var extBacking: Int = 4
    private var sameBacking: Int = 5

    context(_: String)
    override val plainVal: Int?
        get() = 1

    context(c: String)
    override var plainVar: Int
        get() = plainBacking
        set(v) {
            plainBacking = v
        }

    context(_: String)
    override val CharSequence.extVal: Int?
        get() = 3

    context(ctx: String)
    override var CharSequence.extVar: Int
        get() = extBacking
        set(v) {
            extBacking = v
        }

    context(_: String)
    override var String.sameExtVar: Int
        get() = sameBacking
        set(v) {
            sameBacking = v
        }
}

context(_: String)
fun Base<String, CharSequence, Int>.readExt(s: String): Int? = s.extVal

context(_: String)
fun Base<String, CharSequence, Int>.writeAndReadExt(s: String, next: Int): Int {
    s.extVar = next
    return s.extVar
}

context(_: String)
fun Base<String, CharSequence, Int>.writeAndReadSameExt(s: String, next: Int): Int {
    val initial = s.sameExtVar
    s.sameExtVar = next
    return if (initial == 5) s.sameExtVar else -1
}

context(_: String)
fun runChecks(base: Base<String, CharSequence, Int>): String {
    if (base.plainVal != 1) return "plainVal"
    if (base.plainVar != 2) return "plainVarGet"
    base.plainVar = 12
    if (base.plainVar != 12) return "plainVarSet"
    if (base.readExt("x") != 3) return "extVal"
    if (base.writeAndReadExt("x", 14) != 14) return "extVar"
    if (base.writeAndReadSameExt("x", 15) != 15) return "sameExtVar"
    return "OK"
}

fun box(): String = context("c") { runChecks(Child()) }

// WITH_STDLIB
// A property getter, a value-class accessor and a constant function are one load or one constant
// behind a call. Whether a caller pastes that body or calls it, it sees the same answers, including
// for a getter that is open, one that is overridden, one that is lateinit, and one that has a
// side effect, which keep their call.
class Box(val width: Int, var height: Int) {
    val area: Int get() = width * height
    val twice: Int get() = width + width
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Meters(val raw: Long) {
    val doubled: Long get() = raw * 2
    fun isZero(): Boolean = raw == 0L
}

open class Base {
    open val label: String get() = "base"
}

class Derived : Base() {
    override val label: String get() = "derived"
}

class Late {
    lateinit var name: String
}

var reads = 0
val counted: Int get() = ++reads

fun constant(): Int = 41

fun total(box: Box, meters: Meters): Long =
    box.width.toLong() + box.height + box.area + box.twice + meters.raw + meters.doubled

fun describe(base: Base): String = base.label

fun box(): String {
    val box = Box(3, 4)
    if (total(box, Meters(10)) != 3L + 4 + 12 + 6 + 10 + 20) return "fail total: ${total(box, Meters(10))}"
    box.height = 5
    if (box.area != 15) return "fail area after write: ${box.area}"
    if (!Meters(0).isZero() || Meters(1).isZero()) return "fail isZero"
    if (describe(Base()) != "base" || describe(Derived()) != "derived") return "fail virtual"
    val late = Late()
    try {
        late.name
        return "fail lateinit read"
    } catch (e: RuntimeException) {
    }
    late.name = "n"
    if (late.name != "n") return "fail lateinit"
    if (counted + counted != 3) return "fail side effect: $reads"
    if (constant() + 1 != 42) return "fail constant"
    return "OK"
}

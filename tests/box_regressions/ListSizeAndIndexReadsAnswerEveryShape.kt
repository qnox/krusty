// WITH_STDLIB

// `size` and `list[i]`, by every shape a list has, and the failure of an index outside it.

enum class Shade { LIGHT, DARK }

class Squares : AbstractList<Int>() {
    override val size: Int get() = 3
    override fun get(index: Int): Int = index * index
}

fun total(xs: List<Int>): Int { var s = 0; for (i in 0 until xs.size) s = s * 7 + xs[i]; return s }

fun size(xs: Collection<Any?>): Int = xs.size

fun joined(xs: List<Any?>): String { var s = ""; for (i in 0 until xs.size) s += "${xs[i]};"; return s }

inline fun outside(read: () -> Any?): Boolean = try {
    read()
    false
} catch (e: IndexOutOfBoundsException) {
    true
}

fun box(): String {
    val fixed = listOf(1, 2, 300)
    val growable = mutableListOf(1, 2, 300)
    val expected = 1 * 49 + 2 * 7 + 300
    if (total(fixed) != expected) return "read-only ${total(fixed)}"
    if (total(growable) != expected) return "growable ${total(growable)}"
    if (total(growable.subList(1, 3)) != 2 * 7 + 300) return "view"
    if (total(Squares()) != 1 * 7 + 4) return "own list ${total(Squares())}"
    if (size(fixed) != 3 || size(growable) != 3 || size(Squares()) != 3) return "size"
    if (size(setOf(1, 2)) != 2 || size(mapOf(1 to 2).keys) != 1) return "other collections"
    if (size(emptyList<Int>()) != 0 || size(mutableListOf<Int>()) != 0) return "empty"
    if (joined(fixed) != "1;2;300;" || joined(growable) != "1;2;300;") return "boxes"
    if (joined(listOf("a", null)) != "a;null;") return "references"
    if (joined(arrayListOf("b", "c")) != "b;c;") return "growable references"
    if (joined(Shade.entries) != "LIGHT;DARK;") return "entries"

    val changed = mutableListOf<Any?>(1, 2)
    changed[1] = "two"
    changed.add(null)
    if (joined(changed) != "1;two;null;" || changed.size != 3) return "changed ${joined(changed)}"
    growable.removeAt(0)
    if (growable.size != 2 || growable[0] != 2) return "removed"

    for (xs in listOf(fixed, growable, emptyList())) {
        if (!outside { xs[-1] } || !outside { xs[xs.size] }) return "bounds of $xs"
        if (!outside { val x: Int = xs[xs.size]; x }) return "number bounds of $xs"
    }
    return "OK"
}

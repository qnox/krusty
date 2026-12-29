// MODULE: lib
// FILE: Arrays.kt
package fixture

fun initializeInts(size: Int, initializer: (Int) -> Int): IntArray =
    IntArray(size, initializer)

fun negatives(size: Int): IntArray = IntArray(size) { -1 }

fun flags(size: Int): BooleanArray = BooleanArray(size) { it != 1 }

fun halves(size: Int): DoubleArray = DoubleArray(size) { it + 0.5 }

class Trail {
    private val indices = IntArray(4) { -1 }

    fun record(slot: Int, value: Int) {
        indices[slot] = value
    }

    fun read(slot: Int): Int = indices[slot]
}

// MODULE: middle(lib)
// FILE: Middle.kt
package fixture

fun trailAfter(slot: Int, value: Int): Trail {
    val trail = Trail()
    trail.record(slot, value)
    return trail
}

// MODULE: main(middle, lib)
// FILE: Consumer.kt
package fixture

fun box(): String {
    var visited = 0
    val empty = initializeInts(0) { error("empty array invokes initializer") }
    if (empty.size != 0) return "empty size: ${empty.size}"

    val ints = initializeInts(3) { index ->
        if (index != visited++) error("initializer order: $index")
        index * 10 - 1
    }
    if (ints.size != 3 || visited != 3) return "size: ${ints.size}, calls: $visited"
    if (ints[0] != -1 || ints[1] != 9 || ints[2] != 19) return "wrong int slots"

    val filled = negatives(3)
    filled[1] = 5
    if (filled.size != 3 || filled[0] != -1 || filled[1] != 5 || filled[2] != -1) {
        return "wrong negatives"
    }

    val booleans = flags(3)
    if (!booleans[0] || booleans[1] || !booleans[2]) return "wrong boolean slots"

    val doubles = halves(2)
    if (doubles[0] != 0.5 || doubles[1] != 1.5) return "wrong double slots"

    val trail = Trail()
    if (trail.read(2) != -1) return "trail start: ${trail.read(2)}"
    trail.record(2, 7)
    if (trail.read(2) != 7 || trail.read(0) != -1) return "trail record"
    val recorded = trailAfter(1, 3)
    if (recorded.read(1) != 3 || recorded.read(3) != -1) return "trail from the middle library"
    return "OK"
}

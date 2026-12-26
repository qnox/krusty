// A library body asks arrays for their iterators, on reference and primitive arrays, directly,
// through `for`, through the closure `withIndex` builds, and beside an unsigned array, which is a
// class of its own implementing `Collection`. On Native and Wasm the body is lowered from the
// library's KLIB, where the call is the member `Array.iterator`.
// WITH_STDLIB
// MODULE: lib
fun joined(items: Array<String>): String {
    val iterator = items.iterator()
    val builder = StringBuilder()
    while (iterator.hasNext()) builder.append(iterator.next()).append(';')
    return builder.toString()
}

fun <T> countOf(items: Array<out T>): Int {
    var count = 0
    for (item in items) count++
    return count
}

fun total(values: IntArray): Int {
    var sum = 0
    val iterator = values.iterator()
    while (iterator.hasNext()) sum += iterator.next()
    return sum
}

fun indexed(items: Array<String>): String {
    val builder = StringBuilder()
    for ((index, item) in items.withIndex()) builder.append(index).append(item)
    return builder.toString()
}

fun indexOfNames(names: Array<String>): Map<String, Int> =
    names.withIndex().map { it.value to it.index }.toMap()

@OptIn(ExperimentalUnsignedTypes::class)
fun withUnsigned(items: Array<String>, unsigned: UIntArray): Int {
    var total = unsigned.size
    val iterator = items.iterator()
    while (iterator.hasNext()) total += iterator.next().length
    for (value in unsigned) total += value.toInt()
    val built = UIntArray(3) { it.toUInt() }
    val asCollection: Collection<UInt> = built
    return total + asCollection.size
}

// MODULE: main(lib)
@OptIn(ExperimentalUnsignedTypes::class)
fun box(): String {
    if (joined(arrayOf("a", "b")) != "a;b;") return "joined: ${joined(arrayOf("a", "b"))}"
    if (countOf(arrayOf(1, 2, 3)) != 3) return "count"
    if (total(intArrayOf(4, 5, 6)) != 15) return "total"
    if (indexed(arrayOf("a", "b")) != "0a1b") return "indexed: ${indexed(arrayOf("a", "b"))}"
    if (indexOfNames(arrayOf("p", "q")).toString() != "{p=0, q=1}") return "index of names"
    if (withUnsigned(arrayOf("ab", "c"), uintArrayOf(4u, 5u)) != 2 + 3 + 9 + 3) return "unsigned"
    return "OK"
}

// A program class extends a library abstract class that the runtime also makes objects of
// (`IntIterator`, which `IntArray.iterator()` stands behind), and the program calls its members
// through the abstract class on both its own subclass and a library-made iterator.
class Countdown(private var left: Int) : IntIterator() {
    override fun hasNext() = left > 0
    override fun nextInt() = left--
}

fun total(iterator: IntIterator): Int {
    var sum = 0
    while (iterator.hasNext()) sum += iterator.next()
    return sum
}

fun totalInts(iterator: IntIterator): Int {
    var sum = 0
    while (iterator.hasNext()) sum += iterator.nextInt()
    return sum
}

fun box(): String {
    val own = total(Countdown(3))
    if (own != 6) return "own $own"
    val library = total(intArrayOf(4, 5).iterator())
    if (library != 9) return "library $library"
    val ownInts = totalInts(Countdown(4))
    if (ownInts != 10) return "ownInts $ownInts"
    val libraryInts = totalInts(intArrayOf(1, 2, 3).iterator())
    if (libraryInts != 6) return "libraryInts $libraryInts"
    return "OK"
}

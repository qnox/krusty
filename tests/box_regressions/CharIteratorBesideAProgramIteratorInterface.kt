// A library class member that narrows the type of the interface member it overrides is called
// through the interface's frame, also where a class of the program makes the program's other calls
// through that interface member dispatch too.

// Never implemented: declaring it is enough to make the program's calls of `Iterator.next` dispatch.
interface Counting : Iterator<Int> {
    override fun next(): Int = 7
}

// The library's own iterators, which no class of the program makes, answer through the same member.
@OptIn(ExperimentalUnsignedTypes::class)
fun library(): String {
    var answers = "${doubleArrayOf(3.5).iterator().next()} ${intArrayOf(1).iterator().next()}"
    answers += " ${longArrayOf(2L).iterator().next()} ${byteArrayOf(3).iterator().next()}"
    answers += " ${booleanArrayOf(true).iterator().next()} ${charArrayOf('c').iterator().next()}"
    answers += " ${(1..3).iterator().next()} ${(4L..5L).iterator().next()} ${('d'..'e').iterator().next()}"
    answers += " ${(6 downTo 1 step 2).iterator().next()} ${uintArrayOf(7u).iterator().next()}"
    answers += " ${ulongArrayOf(8uL).iterator().next()} ${(9u..10u).iterator().next()}"
    return answers
}

fun box(): String {
    val numbers = listOf(4, 5).iterator().next()
    val chars: CharSequence = "ab"
    val letters = chars.iterator()
    val first: Char = letters.next()
    val answers = "$numbers $first ${letters.next()}"
    if (answers != "4 a b") return answers
    val made = library()
    return if (made == "3.5 1 2 3 true c 1 4 d 6 7 8 9") "OK" else made
}

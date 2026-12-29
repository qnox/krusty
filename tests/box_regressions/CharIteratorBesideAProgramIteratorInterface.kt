// A library class member that narrows the type of the interface member it overrides is called
// through the interface's frame, also where a class of the program makes the program's other calls
// through that interface member dispatch too.

// Never implemented: declaring it is enough to make the program's calls of `Iterator.next` dispatch.
interface Counting : Iterator<Int> {
    override fun next(): Int = 7
}

fun box(): String {
    val numbers = listOf(4, 5).iterator().next()
    val chars: CharSequence = "ab"
    val letters = chars.iterator()
    val first: Char = letters.next()
    val answers = "$numbers $first ${letters.next()}"
    return if (answers == "4 a b") "OK" else answers
}

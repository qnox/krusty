interface Wide {
    fun make(): CharSequence
}

interface Narrow {
    fun make(): String
}

abstract class Pick : Wide, Narrow {
    fun length(): Int = make().length

    fun asStr(): String = make()

    fun asCs(): CharSequence = make()

    fun asAny(): Any = make()

    fun asComparable(): Comparable<String> = make()

    fun isStr(): Boolean = make() is String

    fun castStr(): String = make() as String

    fun castCs(): CharSequence = make() as CharSequence

    fun charAt(): Char = make()[0]

    fun sub(): CharSequence = make().subSequence(0, 2)

    fun eqNull(): Boolean = make() == null

    fun refEq(x: Any?): Boolean = make() === x

    fun blockAsCs(): CharSequence = run { make() }

    fun csLen(): Int = (make() as CharSequence).length
}

class Word(private val value: String) : Pick() {
    override fun make(): String = value
}

fun box(): String {
    val w = Word("hello")
    return if (
        w.length() == 5 &&
        w.asStr() == "hello" &&
        w.asCs() == "hello" &&
        w.asAny() == "hello" &&
        w.asComparable().compareTo("hello") == 0 &&
        w.isStr() &&
        w.castStr() == "hello" &&
        w.castCs() == "hello" &&
        w.charAt() == 'h' &&
        w.sub() == "he" &&
        !w.eqNull() &&
        !w.refEq("other") &&
        w.blockAsCs() == "hello" &&
        w.csLen() == 5
    ) "OK" else "FAIL"
}

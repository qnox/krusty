// WITH_STDLIB
// OPTIONAL_JVM_INLINE_ANNOTATION
// `IndexedValue`, `Pair`, the progression classes, the primitive iterators and boxes are classifiers whose instances the Native
// runtime makes. A type check against one, through `Any`, answers true for an instance however the
// instance was made, and false for anything else.
fun isIndexed(value: Any?): Boolean = value is IndexedValue<*>
fun isPair(value: Any?): Boolean = value is Pair<*, *>
fun isIntProgression(value: Any?): Boolean = value is IntProgression
fun isLongProgression(value: Any?): Boolean = value is LongProgression
fun isCharProgression(value: Any?): Boolean = value is CharProgression
fun isUIntProgression(value: Any?): Boolean = value is UIntProgression
fun isULongProgression(value: Any?): Boolean = value is ULongProgression
fun isAppendable(value: Any?): Boolean = value is Appendable

fun isEnum(value: Any?): Boolean = value is Enum<*>
fun isTag(value: Any?): Boolean = value is Tag
fun isIntIterator(value: Any?): Boolean = value is IntIterator
fun isCharIterator(value: Any?): Boolean = value is CharIterator

enum class Shade { Dark }

OPTIONAL_JVM_INLINE_ANNOTATION
value class Tag(val code: Int)

fun box(): String {
    val fromWithIndex: Any = listOf("a", "b").withIndex().first()
    val fromConstructor: Any = IndexedValue(3, "c")
    if (!isIndexed(fromWithIndex)) return "withIndex() element is not an IndexedValue"
    if (!isIndexed(fromConstructor)) return "IndexedValue(...) is not an IndexedValue"
    if (isIndexed(Pair(1, "a")) || isIndexed("a") || isIndexed(null)) return "a non-IndexedValue is an IndexedValue"

    val pairs: List<Any> = listOf(1 to "a", Pair(2, 3), listOf(1, 2).zip(listOf(3, 4)).first(), mapOf(1 to 2).entries.first().toPair())
    if (!pairs.all { isPair(it) }) return "a Pair is not a Pair: ${pairs.map { isPair(it) }}"
    if (isPair(fromWithIndex) || isPair(listOf(1, 2)) || isPair(null)) return "a non-Pair is a Pair"

    val int: Any = 1..5
    val intStep: Any = (1..9).step(2)
    val long: Any = 1L..5L
    val char: Any = 'a'..'e'
    val uint: Any = 1u..5u
    val ulong: Any = 1uL..5uL
    if (!isIntProgression(int) || !isIntProgression(intStep)) return "an IntRange or IntProgression is not an IntProgression"
    if (!isLongProgression(long)) return "a LongRange is not a LongProgression"
    if (!isCharProgression(char)) return "a CharRange is not a CharProgression"
    if (!isUIntProgression(uint)) return "a UIntRange is not a UIntProgression"
    if (!isULongProgression(ulong)) return "a ULongRange is not a ULongProgression"
    val all = listOf(int, long, char, uint, ulong)
    val answers = all.map { listOf(isIntProgression(it), isLongProgression(it), isCharProgression(it), isUIntProgression(it), isULongProgression(it)) }
    for ((index, answer) in answers.withIndex()) {
        if (answer.count { it } != 1 || !answer[index]) return "progression $index answered $answer"
    }
    if (isIntProgression(fromWithIndex) || isLongProgression("a") || isCharProgression(null)) return "a non-progression is a progression"
    if (!isAppendable(StringBuilder("a")) || !isAppendable(StringBuilder().apply { append("b") })) return "a StringBuilder is not an Appendable"
    if (isAppendable("a") || isAppendable(fromWithIndex) || isAppendable(null)) return "a non-Appendable is an Appendable"
    if (!isEnum(Shade.Dark) || !isEnum(listOf(Shade.Dark).first())) return "an enum entry is not an Enum"
    if (isEnum("Dark") || isEnum(1) || isEnum(null)) return "a non-enum is an Enum"
    val boxedTags: List<Any> = listOf(Tag(1), Tag(2))
    if (!boxedTags.all { isTag(it) }) return "a boxed value class is not its class"
    if (isTag(1) || isTag(fromWithIndex) || isTag(null)) return "a non-Tag is a Tag"
    val ints: Any = intArrayOf(1, 2).iterator()
    val chars: Any = charArrayOf('a').iterator()
    if (!isIntIterator(ints) || !isCharIterator(chars)) return "a primitive array's iterator is not its iterator class"
    if (isIntIterator(chars) || isCharIterator(ints) || isIntIterator(listOf(1).iterator())) return "a wrong iterator is a primitive iterator"
    return "OK"
}

// A class writes an inherited interface default at the types its supertype applies. Every signature
// the default is called through (the interface's own bound, a wider one it overrides, a primitive's
// box) reaches that member.

// FILE: declarations.kt
interface Sink<T> {
    fun put(x: T): String
    fun get(): T
    var item: T
}

var kept: Any? = null

interface TextSink<T : CharSequence> : Sink<T> {
    override fun put(x: T): String = "text " + x.length
    override fun get(): T = item
    override var item: T
        get() = kept as T
        set(value) {
            kept = value
        }
}

interface NumberSink<T : Number> : Sink<T> {
    override fun put(x: T): String = "number " + x.toInt()
    override fun get(): T = item
    override var item: T
        get() = kept as T
        set(value) {
            kept = value
        }
}

interface Pairs<A, B> { fun two(a: A, b: B): String }
interface BoundedPairs<A : CharSequence, B : Number> : Pairs<A, B> {
    override fun two(a: A, b: B): String = "" + a.length + b.toInt()
}
interface HalfPairs<A : CharSequence> : BoundedPairs<A, Int>

// FILE: main.kt
interface DeepSink<T : String> : TextSink<T> { override fun put(x: T): String = "deep " + x.length }

class OfText : TextSink<String>
class OfNumber : NumberSink<Int>
class OfDeep : DeepSink<String>
class OfPairs : BoundedPairs<String, Int>
class OfHalf : HalfPairs<String>
abstract class Middle : TextSink<String>
class BelowMiddle : Middle()

class Declared : TextSink<String> {
    override fun put(x: String): String = "declared " + x.length
    override fun get(): String = "own"
    override var item: String = "own"
}

fun <T> through(sink: Sink<T>, first: T): String {
    sink.item = first
    return sink.put(first) + " " + sink.item + sink.get()
}

fun <T : CharSequence> bounded(sink: TextSink<T>, first: T): String {
    sink.item = first
    return sink.put(first) + " " + sink.item + sink.get()
}

fun box(): String {
    val text = through(OfText(), "ab")
    if (text != "text 2 abab") return "text: " + text
    val number = through(OfNumber(), 4)
    if (number != "number 4 44") return "number: " + number
    val deep = through(OfDeep(), "ab")
    if (deep != "deep 2 abab") return "deep: " + deep
    val below = through(BelowMiddle(), "ab")
    if (below != "text 2 abab") return "below: " + below
    val declared = through(Declared(), "ab")
    if (declared != "declared 2 abown") return "declared: " + declared
    if (bounded(OfText(), "xyz") != "text 3 xyzxyz") return "bounded text"
    if (bounded(OfDeep(), "xyz") != "deep 3 xyzxyz") return "bounded deep"
    if (bounded(BelowMiddle(), "xyz") != "text 3 xyzxyz") return "bounded below"
    if ((OfPairs() as Pairs<String, Int>).two("abc", 4) != "34") return "pairs"
    if ((OfHalf() as Pairs<String, Int>).two("abc", 4) != "34") return "half pairs"
    if (OfHalf().two("abc", 4) != "34") return "half direct"
    return "OK"
}

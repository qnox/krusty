// The members a superclass supplies by delegation implement those of an added interface whatever
// declares it: the library, a generic interface, or one of value classes. The superclass may be
// generic or local, and the class that adds the interface may be local or anonymous.

interface Source<T> {
    val value: T
    val T.twice: T
    fun compareTo(other: Int): Int
    fun listed(element: T): List<T>
    suspend fun sent(element: T): T
}

class IntSource : Source<Int> {
    override val value = 3
    override val Int.twice: Int get() = this * 2
    override fun compareTo(other: Int): Int = 3 - other
    override fun listed(element: Int): List<Int> = listOf(element)
    override suspend fun sent(element: Int): Int = element
}

open class Ints(source: Source<Int>) : Source<Int> by source
open class Same<A>(source: Source<A>) : Source<A> by source
abstract class Texts(texts: List<String>) : List<String> by texts

interface Valued {
    val value: Int
    val Int.twice: Int
}

interface Sent<X> {
    suspend fun sent(element: X): X
    fun listed(element: X): List<X>
}

interface Sized {
    val size: Int
    fun isEmpty(): Boolean
    fun get(index: Int): String
}

class ComparableInts(source: Source<Int>) : Ints(source), Comparable<Int>
class ValuedInts(source: Source<Int>) : Ints(source), Valued, Sent<Int>
class ValuedSame(source: Source<Int>) : Same<Int>(source), Valued, Sent<Int>
class SentSame<B>(source: Source<B>) : Same<B>(source), Sent<B>
class SizedTexts(texts: List<String>) : Texts(texts), Sized

OPTIONAL_JVM_INLINE_ANNOTATION
value class Meters(val value: Int)

interface Channel<E> {
    var last: E
    fun send(element: E): E
}

class Stored<E>(override var last: E) : Channel<E> {
    override fun send(element: E): E = element
}

open class Lengths(channel: Channel<Meters>) : Channel<Meters> by channel
open class Longs(channel: Channel<Long>) : Channel<Long> by channel
open class Unsigned(channel: Channel<UInt>) : Channel<UInt> by channel
open class Words(channel: Channel<String>) : Channel<String> by channel

interface LengthMembers {
    var last: Meters
    fun send(element: Meters): Meters
}

interface LongMembers {
    val last: Long
    fun send(element: Long): Long
}

interface UnsignedMembers {
    var last: UInt
    fun send(element: UInt): UInt
}

interface WordMembers {
    val last: CharSequence
    fun send(element: String): Any
}

class LengthsHere(channel: Channel<Meters>) : Lengths(channel), LengthMembers
interface Answers<X> {
    fun answer(): X
    val answered: X
}

class Answering<X>(override val answered: X) : Answers<X> {
    override fun answer(): X = answered
}

open class AnswersSame<X>(answers: Answers<X>) : Answers<X> by answers

interface Counts {
    fun answer(): Int
    val answered: Int
}

class CountsHere(answers: Answers<Int>) : AnswersSame<Int>(answers), Counts

interface Acts {
    fun answer()
}

class ActsHere(answers: Answers<Unit>) : AnswersSame<Unit>(answers), Acts

fun count(counts: Counts): Int = counts.answer() + counts.answered

fun act(acts: Acts): Boolean = acts.answer() == Unit

class LongsHere(channel: Channel<Long>) : Longs(channel), LongMembers
class UnsignedHere(channel: Channel<UInt>) : Unsigned(channel), UnsignedMembers
class WordsHere(channel: Channel<String>) : Words(channel), WordMembers

fun read(valued: Valued): String = with(valued) { "$value ${4.twice}" }

fun <X> list(sent: Sent<X>, element: X): String = sent.listed(element).toString()

fun box(): String {
    val comparable: Comparable<Int> = ComparableInts(IntSource())
    if (comparable.compareTo(1) != 2) return "comparable"
    if (read(ValuedInts(IntSource())) != "3 8" || list(ValuedInts(IntSource()), 9) != "[9]") return "ints"
    if (read(ValuedSame(IntSource())) != "3 8" || list(ValuedSame(IntSource()), 9) != "[9]") return "same"
    if (list(SentSame(IntSource()), 8) != "[8]") return "sent"
    val sized: Sized = SizedTexts(listOf("a", "b"))
    if ("${sized.size} ${sized.isEmpty()} ${sized.get(1)}" != "2 false b") return "sized"

    class LocalInts(source: Source<Int>) : Ints(source), Valued
    open class LocalBase(source: Source<Int>) : Source<Int> by source
    class OverLocalBase(source: Source<Int>) : LocalBase(source), Valued
    if (read(LocalInts(IntSource())) != "3 8" || read(OverLocalBase(IntSource())) != "3 8") return "local"
    val anonymous: Valued = object : Ints(IntSource()), Valued {}
    if (read(anonymous) != "3 8") return "anonymous"

    val lengths: LengthMembers = LengthsHere(Stored(Meters(1)))
    lengths.last = Meters(7)
    if (lengths.last.value + lengths.send(Meters(2)).value != 9) return "lengths"
    val longs: LongMembers = LongsHere(Stored(5L))
    if (longs.last + longs.send(3L) != 8L) return "longs"
    val unsigned: UnsignedMembers = UnsignedHere(Stored(1u))
    unsigned.last = 4294967295u
    if ("${unsigned.last} ${unsigned.send(2u)}" != "4294967295 2") return "unsigned"
    if (count(CountsHere(Answering(4))) != 8) return "counts"
    if (!act(ActsHere(Answering(Unit)))) return "acts"
    val words: WordMembers = WordsHere(Stored("x"))
    return if ("${words.last}${words.send("y")}" == "xy") "OK" else "words"
}

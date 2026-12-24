// A loop over a class that implements Iterator stores the iterable itself and reads each element
// through the class's own next(), whose result type is more specific than the protocol's.
class Walk(private val limit: Int) : Iterator<Int> {
    private var position = 0
    var hasNextCalls = 0
    var ownNextCalls = 0
    override fun hasNext(): Boolean {
        hasNextCalls++
        return position < limit
    }
    override fun next(): Int {
        ownNextCalls++
        return position++
    }
    fun next(skip: Int): Int {
        position += skip
        return -1
    }
}

interface Cursor : Iterator<String>

class Words(private val words: List<String>) : Cursor {
    private var index = 0
    var ownNextCalls = 0
    override fun hasNext() = index < words.size
    override fun next(): String {
        ownNextCalls++
        return words[index++]
    }
}

abstract class Base : Iterator<Long>

class Counter(private val limit: Long) : Base() {
    private var current = 0L
    var ownNextCalls = 0
    override fun hasNext() = current < limit
    override fun next(): Long {
        ownNextCalls++
        return current++
    }
}

fun box(): String {
    val walk = Walk(4)
    var sum = 0
    for (value in walk) sum += value
    if (sum != 6) return "walk sum $sum"
    if (walk.ownNextCalls != 4) return "walk next calls ${walk.ownNextCalls}"
    if (walk.hasNextCalls != 5) return "walk hasNext calls ${walk.hasNextCalls}"

    val words = Words(listOf("O", "K"))
    var text = ""
    for (word in words) text += word
    if (text != "OK") return "words $text"
    if (words.ownNextCalls != 2) return "words next calls ${words.ownNextCalls}"

    val cursor: Cursor = Words(listOf("a", "b", "c"))
    var joined = ""
    for (word in cursor) joined += word
    if (joined != "abc") return "cursor $joined"

    val counter = Counter(3L)
    var total = 0L
    for (value in counter) total += value
    if (total != 3L) return "counter $total"
    if (counter.ownNextCalls != 3) return "counter next calls ${counter.ownNextCalls}"

    // The protocol's own type and an explicit iterator() call keep calling Iterator.next().
    val protocol: Iterator<Int> = Walk(3)
    var protocolSum = 0
    for (value in protocol) protocolSum += value
    if (protocolSum != 3) return "protocol sum $protocolSum"
    val explicit = Walk(3)
    var explicitSum = 0
    for (value in explicit.iterator()) explicitSum += value
    if (explicitSum != 3) return "explicit sum $explicitSum"
    if (explicit.ownNextCalls != 3) return "explicit next calls ${explicit.ownNextCalls}"
    return "OK"
}

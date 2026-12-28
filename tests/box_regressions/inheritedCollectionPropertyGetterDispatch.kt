open class A1 {
    open val size: Int = 56
}

class A2 : A1(), Collection<String> {
    override fun contains(element: String) = false
    override fun containsAll(elements: Collection<String>) = false
    override fun isEmpty() = true
    override fun iterator(): Iterator<String> = emptyList<String>().iterator()
}

open class MultiA {
    open val size: Int = 11
}

open class MultiB : MultiA() {
    override val size: Int = 22
}

class MultiC : MultiB(), Collection<String> {
    override fun contains(element: String) = false
    override fun containsAll(elements: Collection<String>) = false
    override fun isEmpty() = true
    override fun iterator(): Iterator<String> = emptyList<String>().iterator()
}

open class MapBase {
    open val size: Int = 1
    open val keys: Set<String> = setOf("k")
    open val entries: Set<Map.Entry<String, Int>> = emptySet()
    open val values: Collection<Int> = listOf(7)
}

class MapSub : MapBase(), Map<String, Int> {
    override fun isEmpty() = true
    override fun containsKey(key: String) = false
    override fun containsValue(value: Int) = false
    override fun get(key: String): Int? = null
}

open class CharBase {
    open val length: Int = 3
    open operator fun get(index: Int): Char = 'z'
}

class CharSub : CharBase(), CharSequence {
    override fun subSequence(startIndex: Int, endIndex: Int): CharSequence = this
}

interface SizeIface {
    val size: Int get() = 44
}

class SizeIfaceImpl : SizeIface

class Delegated(d: SizeIface) : SizeIface by d, Collection<String> {
    override fun contains(element: String) = false
    override fun containsAll(elements: Collection<String>) = false
    override fun isEmpty() = true
    override fun iterator(): Iterator<String> = emptyList<String>().iterator()
}

open class CollBase : Collection<String> {
    override val size: Int = 33
    override fun contains(element: String) = false
    override fun containsAll(elements: Collection<String>) = false
    override fun isEmpty() = true
    override fun iterator(): Iterator<String> = emptyList<String>().iterator()
}

class CollSub : CollBase()

open class APrivateSizeBase {
    private val size: Int = 99
}

interface ConcreteSizeIface {
    val size: Int get() = 67
}

class PrivateAndConcreteSub : APrivateSizeBase(), ConcreteSizeIface

fun box(): String {
    if (A2().size != 56) return "fail a2"
    if (MultiC().size != 22) return "fail multic"
    val m = MapSub()
    if (m.size != 1 || m.keys != setOf("k") || m.entries != emptySet<Any>() || m.values != listOf(7)) {
        return "fail map"
    }
    if (CharSub().length != 3) return "fail char"
    if (Delegated(SizeIfaceImpl()).size != 44) return "fail delegated"
    if (CollSub().size != 33) return "fail collsub"
    if (PrivateAndConcreteSub().size != 67) return "fail private"
    return "OK"
}

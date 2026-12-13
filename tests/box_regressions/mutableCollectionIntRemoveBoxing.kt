OPTIONAL_JVM_INLINE_ANNOTATION
value class Z(val x: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Z2(val z: Z)

OPTIONAL_JVM_INLINE_ANNOTATION
value class ZUInt(val x: UInt)

open class OpenIntMC : MutableCollection<Int> {
    private val backing = mutableListOf(42, 7)
    override val size: Int get() = backing.size
    override fun contains(element: Int): Boolean = backing.contains(element)
    override fun containsAll(elements: Collection<Int>): Boolean = backing.containsAll(elements)
    override fun isEmpty(): Boolean = backing.isEmpty()
    override fun iterator(): MutableIterator<Int> = backing.iterator()
    override fun add(element: Int): Boolean = backing.add(element)
    override fun addAll(elements: Collection<Int>): Boolean = backing.addAll(elements)
    override fun clear() = backing.clear()
    override fun remove(element: Int): Boolean = backing.remove(element)
    override fun removeAll(elements: Collection<Int>): Boolean = backing.removeAll(elements)
    override fun retainAll(elements: Collection<Int>): Boolean = backing.retainAll(elements)
}

class SubIntMC : OpenIntMC() {
    override fun remove(element: Int): Boolean = super.remove(element)
}

open class OpenZMC : MutableCollection<Z> {
    private val backing = mutableListOf(Z(11), Z(12))
    override val size: Int get() = backing.size
    override fun contains(element: Z): Boolean = backing.contains(element)
    override fun containsAll(elements: Collection<Z>): Boolean = backing.containsAll(elements)
    override fun isEmpty(): Boolean = backing.isEmpty()
    override fun iterator(): MutableIterator<Z> = backing.iterator()
    override fun add(element: Z): Boolean = backing.add(element)
    override fun addAll(elements: Collection<Z>): Boolean = backing.addAll(elements)
    override fun clear() = backing.clear()
    override fun remove(element: Z): Boolean = backing.remove(element)
    override fun removeAll(elements: Collection<Z>): Boolean = backing.removeAll(elements)
    override fun retainAll(elements: Collection<Z>): Boolean = backing.retainAll(elements)
}

class SubZMC : OpenZMC() {
    override fun remove(element: Z): Boolean = super.remove(element)
}

class UIntMC : MutableCollection<UInt> {
    private val backing = mutableListOf(9u, 10u)
    override val size: Int get() = backing.size
    override fun contains(element: UInt): Boolean = backing.contains(element)
    override fun containsAll(elements: Collection<UInt>): Boolean = backing.containsAll(elements)
    override fun isEmpty(): Boolean = backing.isEmpty()
    override fun iterator(): MutableIterator<UInt> = backing.iterator()
    override fun add(element: UInt): Boolean = backing.add(element)
    override fun addAll(elements: Collection<UInt>): Boolean = backing.addAll(elements)
    override fun clear() = backing.clear()
    override fun remove(element: UInt): Boolean = backing.remove(element)
    override fun removeAll(elements: Collection<UInt>): Boolean = backing.removeAll(elements)
    override fun retainAll(elements: Collection<UInt>): Boolean = backing.retainAll(elements)
}

class Z2MC : MutableCollection<Z2> {
    private val backing = mutableListOf(Z2(Z(3)))
    override val size: Int get() = backing.size
    override fun contains(element: Z2): Boolean = backing.contains(element)
    override fun containsAll(elements: Collection<Z2>): Boolean = backing.containsAll(elements)
    override fun isEmpty(): Boolean = backing.isEmpty()
    override fun iterator(): MutableIterator<Z2> = backing.iterator()
    override fun add(element: Z2): Boolean = backing.add(element)
    override fun addAll(elements: Collection<Z2>): Boolean = backing.addAll(elements)
    override fun clear() = backing.clear()
    override fun remove(element: Z2): Boolean = backing.remove(element)
    override fun removeAll(elements: Collection<Z2>): Boolean = backing.removeAll(elements)
    override fun retainAll(elements: Collection<Z2>): Boolean = backing.retainAll(elements)
}

class ZUIntMC : MutableCollection<ZUInt> {
    private val backing = mutableListOf(ZUInt(5u))
    override val size: Int get() = backing.size
    override fun contains(element: ZUInt): Boolean = backing.contains(element)
    override fun containsAll(elements: Collection<ZUInt>): Boolean = backing.containsAll(elements)
    override fun isEmpty(): Boolean = backing.isEmpty()
    override fun iterator(): MutableIterator<ZUInt> = backing.iterator()
    override fun add(element: ZUInt): Boolean = backing.add(element)
    override fun addAll(elements: Collection<ZUInt>): Boolean = backing.addAll(elements)
    override fun clear() = backing.clear()
    override fun remove(element: ZUInt): Boolean = backing.remove(element)
    override fun removeAll(elements: Collection<ZUInt>): Boolean = backing.removeAll(elements)
    override fun retainAll(elements: Collection<ZUInt>): Boolean = backing.retainAll(elements)
}

fun consumeInt(x: Int): Int = x + 1
fun consumeAny(x: Any): String = x.toString()

class UsesParamInt : MutableCollection<Int> {
    override val size: Int get() = 0
    override fun contains(element: Int): Boolean = false
    override fun containsAll(elements: Collection<Int>): Boolean = false
    override fun isEmpty(): Boolean = true
    override fun iterator(): MutableIterator<Int> = mutableListOf<Int>().iterator()
    override fun add(element: Int): Boolean = false
    override fun addAll(elements: Collection<Int>): Boolean = false
    override fun clear() {}
    override fun remove(element: Int): Boolean {
        val a = consumeInt(element)
        val b = consumeAny(element)
        return a > 0 && b.isNotEmpty()
    }
    override fun removeAll(elements: Collection<Int>): Boolean = false
    override fun retainAll(elements: Collection<Int>): Boolean = false
}

class UsesParamZ : MutableCollection<Z> {
    override val size: Int get() = 0
    override fun contains(element: Z): Boolean = false
    override fun containsAll(elements: Collection<Z>): Boolean = false
    override fun isEmpty(): Boolean = true
    override fun iterator(): MutableIterator<Z> = mutableListOf<Z>().iterator()
    override fun add(element: Z): Boolean = false
    override fun addAll(elements: Collection<Z>): Boolean = false
    override fun clear() {}
    override fun remove(element: Z): Boolean {
        val a = consumeInt(element.x)
        val b = consumeAny(element)
        return a > 0 && b.isNotEmpty()
    }
    override fun removeAll(elements: Collection<Z>): Boolean = false
    override fun retainAll(elements: Collection<Z>): Boolean = false
}

class DelInt(private val d: MutableCollection<Int>) : MutableCollection<Int> by d
class DelZ(private val d: MutableCollection<Z>) : MutableCollection<Z> by d

OPTIONAL_JVM_INLINE_ANNOTATION
value class InlineIntMC(private val mc: MutableCollection<Int>) : MutableCollection<Int> {
    override val size: Int get() = mc.size
    override fun contains(element: Int): Boolean = mc.contains(element)
    override fun containsAll(elements: Collection<Int>): Boolean = mc.containsAll(elements)
    override fun isEmpty(): Boolean = mc.isEmpty()
    override fun iterator(): MutableIterator<Int> = mc.iterator()
    override fun add(element: Int): Boolean = mc.add(element)
    override fun addAll(elements: Collection<Int>): Boolean = mc.addAll(elements)
    override fun clear() = mc.clear()
    override fun remove(element: Int): Boolean = mc.remove(element)
    override fun removeAll(elements: Collection<Int>): Boolean = mc.removeAll(elements)
    override fun retainAll(elements: Collection<Int>): Boolean = mc.retainAll(elements)
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class InlineZMC(private val mc: MutableCollection<Z>) : MutableCollection<Z> {
    override val size: Int get() = mc.size
    override fun contains(element: Z): Boolean = mc.contains(element)
    override fun containsAll(elements: Collection<Z>): Boolean = mc.containsAll(elements)
    override fun isEmpty(): Boolean = mc.isEmpty()
    override fun iterator(): MutableIterator<Z> = mc.iterator()
    override fun add(element: Z): Boolean = mc.add(element)
    override fun addAll(elements: Collection<Z>): Boolean = mc.addAll(elements)
    override fun clear() = mc.clear()
    override fun remove(element: Z): Boolean = mc.remove(element)
    override fun removeAll(elements: Collection<Z>): Boolean = mc.removeAll(elements)
    override fun retainAll(elements: Collection<Z>): Boolean = mc.retainAll(elements)
}

interface IntMCI : MutableCollection<Int> {
    override fun remove(element: Int): Boolean = element == 7
}

class ImplIntMCI : IntMCI {
    override val size: Int get() = 0
    override fun contains(element: Int): Boolean = false
    override fun containsAll(elements: Collection<Int>): Boolean = false
    override fun isEmpty(): Boolean = true
    override fun iterator(): MutableIterator<Int> = mutableListOf<Int>().iterator()
    override fun add(element: Int): Boolean = false
    override fun addAll(elements: Collection<Int>): Boolean = false
    override fun clear() {}
    override fun removeAll(elements: Collection<Int>): Boolean = false
    override fun retainAll(elements: Collection<Int>): Boolean = false
}

interface ZMCI : MutableCollection<Z> {
    override fun remove(element: Z): Boolean = element.x == 11
}

class ImplZMCI : ZMCI {
    override val size: Int get() = 0
    override fun contains(element: Z): Boolean = false
    override fun containsAll(elements: Collection<Z>): Boolean = false
    override fun isEmpty(): Boolean = true
    override fun iterator(): MutableIterator<Z> = mutableListOf<Z>().iterator()
    override fun add(element: Z): Boolean = false
    override fun addAll(elements: Collection<Z>): Boolean = false
    override fun clear() {}
    override fun removeAll(elements: Collection<Z>): Boolean = false
    override fun retainAll(elements: Collection<Z>): Boolean = false
}

interface SubIntMCI : IntMCI

class ImplSubIntMCI : SubIntMCI {
    override val size: Int get() = 0
    override fun contains(element: Int): Boolean = false
    override fun containsAll(elements: Collection<Int>): Boolean = false
    override fun isEmpty(): Boolean = true
    override fun iterator(): MutableIterator<Int> = mutableListOf<Int>().iterator()
    override fun add(element: Int): Boolean = false
    override fun addAll(elements: Collection<Int>): Boolean = false
    override fun clear() {}
    override fun removeAll(elements: Collection<Int>): Boolean = false
    override fun retainAll(elements: Collection<Int>): Boolean = false
}

interface SubZMCI : ZMCI

class ImplSubZMCI : SubZMCI {
    override val size: Int get() = 0
    override fun contains(element: Z): Boolean = false
    override fun containsAll(elements: Collection<Z>): Boolean = false
    override fun isEmpty(): Boolean = true
    override fun iterator(): MutableIterator<Z> = mutableListOf<Z>().iterator()
    override fun add(element: Z): Boolean = false
    override fun addAll(elements: Collection<Z>): Boolean = false
    override fun clear() {}
    override fun removeAll(elements: Collection<Z>): Boolean = false
    override fun retainAll(elements: Collection<Z>): Boolean = false
}

interface UIntMCI : MutableCollection<UInt> {
    override fun remove(element: UInt): Boolean = element == 13u
}

interface SubUIntMCI : UIntMCI

class ImplSubUIntMCI : SubUIntMCI {
    override val size: Int get() = 0
    override fun contains(element: UInt): Boolean = false
    override fun containsAll(elements: Collection<UInt>): Boolean = false
    override fun isEmpty(): Boolean = true
    override fun iterator(): MutableIterator<UInt> = mutableListOf<UInt>().iterator()
    override fun add(element: UInt): Boolean = false
    override fun addAll(elements: Collection<UInt>): Boolean = false
    override fun clear() {}
    override fun removeAll(elements: Collection<UInt>): Boolean = false
    override fun retainAll(elements: Collection<UInt>): Boolean = false
}

abstract class AbsIntMC : MutableCollection<Int>

class ConcreteAbsIntMC : AbsIntMC() {
    private val backing = mutableListOf(5)
    override val size: Int get() = backing.size
    override fun contains(element: Int): Boolean = backing.contains(element)
    override fun containsAll(elements: Collection<Int>): Boolean = backing.containsAll(elements)
    override fun isEmpty(): Boolean = backing.isEmpty()
    override fun iterator(): MutableIterator<Int> = backing.iterator()
    override fun add(element: Int): Boolean = backing.add(element)
    override fun addAll(elements: Collection<Int>): Boolean = backing.addAll(elements)
    override fun clear() = backing.clear()
    override fun remove(element: Int): Boolean = backing.remove(element)
    override fun removeAll(elements: Collection<Int>): Boolean = backing.removeAll(elements)
    override fun retainAll(elements: Collection<Int>): Boolean = backing.retainAll(elements)
}

@Suppress("UNCHECKED_CAST")
fun checkWrongType(mc: MutableCollection<*>): Boolean {
    val raw = mc as MutableCollection<Any?>
    return !raw.contains("wrong") && !raw.remove("wrong")
}

fun box(): String {
    val subInt = SubIntMC()
    if (!subInt.remove(42) || subInt.remove(99)) return "fail subInt"
    val superInt: MutableCollection<Int> = OpenIntMC()
    if (!superInt.remove(7) || !checkWrongType(superInt)) return "fail superInt"

    val subZ = SubZMC()
    if (!subZ.remove(Z(11)) || subZ.remove(Z(99))) return "fail subZ"
    val superZ: MutableCollection<Z> = OpenZMC()
    if (!superZ.remove(Z(12)) || !checkWrongType(superZ)) return "fail superZ"

    val uIntMc = UIntMC()
    if (!uIntMc.contains(9u) || uIntMc.contains(99u)) return "fail uint contains"
    if (!uIntMc.remove(9u) || uIntMc.remove(99u)) return "fail uint remove"
    if (!checkWrongType(uIntMc)) return "fail uint bridge"

    val z2Mc = Z2MC()
    if (!z2Mc.remove(Z2(Z(3))) || z2Mc.remove(Z2(Z(4)))) return "fail z2"

    val zUIntMc = ZUIntMC()
    if (!zUIntMc.remove(ZUInt(5u)) || zUIntMc.remove(ZUInt(6u))) return "fail zUInt"

    if (!UsesParamInt().remove(3) || !UsesParamZ().remove(Z(3))) return "fail usesParam"

    val delInt = DelInt(mutableListOf(8))
    if (!delInt.remove(8) || !checkWrongType(delInt)) return "fail delInt"
    val delZ: MutableCollection<Z> = DelZ(mutableListOf(Z(8)))
    if (!delZ.remove(Z(8)) || !checkWrongType(delZ)) return "fail delZ"

    val inlineInt = InlineIntMC(mutableListOf(13))
    if (!inlineInt.remove(13) || !checkWrongType(inlineInt)) return "fail inlineInt"
    val inlineZ = InlineZMC(mutableListOf(Z(14)))
    if (!inlineZ.remove(Z(14)) || !checkWrongType(inlineZ)) return "fail inlineZ"

    val implInt = ImplIntMCI()
    if (!implInt.remove(7) || implInt.remove(8) || !checkWrongType(implInt)) return "fail implInt"
    val implZ = ImplZMCI()
    if (!implZ.remove(Z(11)) || implZ.remove(Z(12))) return "fail implZ"
    val implSubInt = ImplSubIntMCI()
    if (!implSubInt.remove(7) || implSubInt.remove(8) || !checkWrongType(implSubInt)) return "fail implSubInt"
    val implSubZ = ImplSubZMCI()
    if (!implSubZ.remove(Z(11)) || implSubZ.remove(Z(12))) return "fail implSubZ"
    val implSubUInt = ImplSubUIntMCI()
    if (!implSubUInt.remove(13u) || implSubUInt.remove(14u)) return "fail implSubUInt"

    val concreteAbs: AbsIntMC = ConcreteAbsIntMC()
    if (!concreteAbs.remove(5) || !checkWrongType(concreteAbs)) return "fail absInt"

    return "OK"
}

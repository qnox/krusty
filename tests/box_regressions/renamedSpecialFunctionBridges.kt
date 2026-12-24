// WITH_STDLIB

OPTIONAL_JVM_INLINE_ANNOTATION
value class IT(val x: Long)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Z(val x: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class S(val s: String)

class MyListString : MutableList<String> {
    override val size: Int get() = 1
    override fun clear() {}
    override fun addAll(elements: Collection<String>): Boolean = false
    override fun addAll(index: Int, elements: Collection<String>): Boolean = false
    override fun add(index: Int, element: String) {}
    override fun add(element: String): Boolean = false
    override fun get(index: Int): String = "S"
    override fun isEmpty(): Boolean = false
    override fun iterator(): MutableIterator<String> = TODO()
    override fun listIterator(): MutableListIterator<String> = TODO()
    override fun listIterator(index: Int): MutableListIterator<String> = TODO()
    override fun removeAt(index: Int): String = "removed:$index"
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<String> = TODO()
    override fun set(index: Int, element: String): String = element
    override fun retainAll(elements: Collection<String>): Boolean = false
    override fun removeAll(elements: Collection<String>): Boolean = false
    override fun remove(element: String): Boolean = false
    override fun lastIndexOf(element: String): Int = -1
    override fun indexOf(element: String): Int = -1
    override fun containsAll(elements: Collection<String>): Boolean = false
    override fun contains(element: String): Boolean = false
}

class MyListNullInt : MutableList<Int?> {
    override val size: Int get() = 1
    override fun clear() {}
    override fun addAll(elements: Collection<Int?>): Boolean = false
    override fun addAll(index: Int, elements: Collection<Int?>): Boolean = false
    override fun add(index: Int, element: Int?) {}
    override fun add(element: Int?): Boolean = false
    override fun get(index: Int): Int? = null
    override fun isEmpty(): Boolean = false
    override fun iterator(): MutableIterator<Int?> = TODO()
    override fun listIterator(): MutableListIterator<Int?> = TODO()
    override fun listIterator(index: Int): MutableListIterator<Int?> = TODO()
    override fun removeAt(index: Int): Int? = if (index == 0) 7 else null
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<Int?> = TODO()
    override fun set(index: Int, element: Int?): Int? = element
    override fun retainAll(elements: Collection<Int?>): Boolean = false
    override fun removeAll(elements: Collection<Int?>): Boolean = false
    override fun remove(element: Int?): Boolean = false
    override fun lastIndexOf(element: Int?): Int = -1
    override fun indexOf(element: Int?): Int = -1
    override fun containsAll(elements: Collection<Int?>): Boolean = false
    override fun contains(element: Int?): Boolean = false
}

class MyListGeneric<T>(private val value: T) : MutableList<T> {
    override val size: Int get() = 1
    override fun clear() {}
    override fun addAll(elements: Collection<T>): Boolean = false
    override fun addAll(index: Int, elements: Collection<T>): Boolean = false
    override fun add(index: Int, element: T) {}
    override fun add(element: T): Boolean = false
    override fun get(index: Int): T = value
    override fun isEmpty(): Boolean = false
    override fun iterator(): MutableIterator<T> = TODO()
    override fun listIterator(): MutableListIterator<T> = TODO()
    override fun listIterator(index: Int): MutableListIterator<T> = TODO()
    override fun removeAt(index: Int): T = value
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<T> = TODO()
    override fun set(index: Int, element: T): T = value
    override fun retainAll(elements: Collection<T>): Boolean = false
    override fun removeAll(elements: Collection<T>): Boolean = false
    override fun remove(element: T): Boolean = false
    override fun lastIndexOf(element: T): Int = -1
    override fun indexOf(element: T): Int = -1
    override fun containsAll(elements: Collection<T>): Boolean = false
    override fun contains(element: T): Boolean = false
}

class MyListBounded<T : CharSequence>(private val value: T) : MutableList<T> {
    override val size: Int get() = 1
    override fun clear() {}
    override fun addAll(elements: Collection<T>): Boolean = false
    override fun addAll(index: Int, elements: Collection<T>): Boolean = false
    override fun add(index: Int, element: T) {}
    override fun add(element: T): Boolean = false
    override fun get(index: Int): T = value
    override fun isEmpty(): Boolean = false
    override fun iterator(): MutableIterator<T> = TODO()
    override fun listIterator(): MutableListIterator<T> = TODO()
    override fun listIterator(index: Int): MutableListIterator<T> = TODO()
    override fun removeAt(index: Int): T = value
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<T> = TODO()
    override fun set(index: Int, element: T): T = value
    override fun retainAll(elements: Collection<T>): Boolean = false
    override fun removeAll(elements: Collection<T>): Boolean = false
    override fun remove(element: T): Boolean = false
    override fun lastIndexOf(element: T): Int = -1
    override fun indexOf(element: T): Int = -1
    override fun containsAll(elements: Collection<T>): Boolean = false
    override fun contains(element: T): Boolean = false
}

class MyListNested : MutableList<List<String>> {
    override val size: Int get() = 1
    override fun clear() {}
    override fun addAll(elements: Collection<List<String>>): Boolean = false
    override fun addAll(index: Int, elements: Collection<List<String>>): Boolean = false
    override fun add(index: Int, element: List<String>) {}
    override fun add(element: List<String>): Boolean = false
    override fun get(index: Int): List<String> = emptyList()
    override fun isEmpty(): Boolean = false
    override fun iterator(): MutableIterator<List<String>> = TODO()
    override fun listIterator(): MutableListIterator<List<String>> = TODO()
    override fun listIterator(index: Int): MutableListIterator<List<String>> = TODO()
    override fun removeAt(index: Int): List<String> = listOf("N")
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<List<String>> = TODO()
    override fun set(index: Int, element: List<String>): List<String> = emptyList()
    override fun retainAll(elements: Collection<List<String>>): Boolean = false
    override fun removeAll(elements: Collection<List<String>>): Boolean = false
    override fun remove(element: List<String>): Boolean = false
    override fun lastIndexOf(element: List<String>): Int = -1
    override fun indexOf(element: List<String>): Int = -1
    override fun containsAll(elements: Collection<List<String>>): Boolean = false
    override fun contains(element: List<String>): Boolean = false
}

class MyListInt : MutableList<Int> {
    override val size: Int get() = 1
    override fun clear() {}
    override fun addAll(elements: Collection<Int>): Boolean = false
    override fun addAll(index: Int, elements: Collection<Int>): Boolean = false
    override fun add(index: Int, element: Int) {}
    override fun add(element: Int): Boolean = false
    override fun get(index: Int): Int = 0
    override fun isEmpty(): Boolean = false
    override fun iterator(): MutableIterator<Int> = TODO()
    override fun listIterator(): MutableListIterator<Int> = TODO()
    override fun listIterator(index: Int): MutableListIterator<Int> = TODO()
    override fun removeAt(index: Int): Int = index + 40
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<Int> = TODO()
    override fun set(index: Int, element: Int): Int = element
    override fun retainAll(elements: Collection<Int>): Boolean = false
    override fun removeAll(elements: Collection<Int>): Boolean = false
    override fun remove(element: Int): Boolean = false
    override fun lastIndexOf(element: Int): Int = -1
    override fun indexOf(element: Int): Int = -1
    override fun containsAll(elements: Collection<Int>): Boolean = false
    override fun contains(element: Int): Boolean = false
}

class MyListZ : MutableList<Z> {
    override val size: Int get() = 1
    override fun clear() {}
    override fun addAll(elements: Collection<Z>): Boolean = false
    override fun addAll(index: Int, elements: Collection<Z>): Boolean = false
    override fun add(index: Int, element: Z) {}
    override fun add(element: Z): Boolean = false
    override fun get(index: Int): Z = Z(0)
    override fun isEmpty(): Boolean = false
    override fun iterator(): MutableIterator<Z> = TODO()
    override fun listIterator(): MutableListIterator<Z> = TODO()
    override fun listIterator(index: Int): MutableListIterator<Z> = TODO()
    override fun removeAt(index: Int): Z = Z(index + 10)
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<Z> = TODO()
    override fun set(index: Int, element: Z): Z = element
    override fun retainAll(elements: Collection<Z>): Boolean = false
    override fun removeAll(elements: Collection<Z>): Boolean = false
    override fun remove(element: Z): Boolean = false
    override fun lastIndexOf(element: Z): Int = -1
    override fun indexOf(element: Z): Int = -1
    override fun containsAll(elements: Collection<Z>): Boolean = false
    override fun contains(element: Z): Boolean = false
}

class MyListLong : MutableList<Long> {
    override val size: Int get() = 1
    override fun clear() {}
    override fun addAll(elements: Collection<Long>): Boolean = false
    override fun addAll(index: Int, elements: Collection<Long>): Boolean = false
    override fun add(index: Int, element: Long) {}
    override fun add(element: Long): Boolean = false
    override fun get(index: Int): Long = 0L
    override fun isEmpty(): Boolean = false
    override fun iterator(): MutableIterator<Long> = TODO()
    override fun listIterator(): MutableListIterator<Long> = TODO()
    override fun listIterator(index: Int): MutableListIterator<Long> = TODO()
    override fun removeAt(index: Int): Long = index + 40L
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<Long> = TODO()
    override fun set(index: Int, element: Long): Long = element
    override fun retainAll(elements: Collection<Long>): Boolean = false
    override fun removeAll(elements: Collection<Long>): Boolean = false
    override fun remove(element: Long): Boolean = false
    override fun lastIndexOf(element: Long): Int = -1
    override fun indexOf(element: Long): Int = -1
    override fun containsAll(elements: Collection<Long>): Boolean = false
    override fun contains(element: Long): Boolean = false
}

class MyListIT : MutableList<IT> {
    override val size: Int get() = 1
    override fun clear() {}
    override fun addAll(elements: Collection<IT>): Boolean = false
    override fun addAll(index: Int, elements: Collection<IT>): Boolean = false
    override fun add(index: Int, element: IT) {}
    override fun add(element: IT): Boolean = false
    override fun get(index: Int): IT = IT(0L)
    override fun isEmpty(): Boolean = false
    override fun iterator(): MutableIterator<IT> = TODO()
    override fun listIterator(): MutableListIterator<IT> = TODO()
    override fun listIterator(index: Int): MutableListIterator<IT> = TODO()
    override fun removeAt(index: Int): IT = IT(index + 10L)
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<IT> = TODO()
    override fun set(index: Int, element: IT): IT = element
    override fun retainAll(elements: Collection<IT>): Boolean = false
    override fun removeAll(elements: Collection<IT>): Boolean = false
    override fun remove(element: IT): Boolean = false
    override fun lastIndexOf(element: IT): Int = -1
    override fun indexOf(element: IT): Int = -1
    override fun containsAll(elements: Collection<IT>): Boolean = false
    override fun contains(element: IT): Boolean = false
}

class MyListNullZ : MutableList<Z?> {
    override val size: Int get() = 1
    override fun clear() {}
    override fun addAll(elements: Collection<Z?>): Boolean = false
    override fun addAll(index: Int, elements: Collection<Z?>): Boolean = false
    override fun add(index: Int, element: Z?) {}
    override fun add(element: Z?): Boolean = false
    override fun get(index: Int): Z? = null
    override fun isEmpty(): Boolean = false
    override fun iterator(): MutableIterator<Z?> = TODO()
    override fun listIterator(): MutableListIterator<Z?> = TODO()
    override fun listIterator(index: Int): MutableListIterator<Z?> = TODO()
    override fun removeAt(index: Int): Z? = if (index == 0) Z(5) else null
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<Z?> = TODO()
    override fun set(index: Int, element: Z?): Z? = element
    override fun retainAll(elements: Collection<Z?>): Boolean = false
    override fun removeAll(elements: Collection<Z?>): Boolean = false
    override fun remove(element: Z?): Boolean = false
    override fun lastIndexOf(element: Z?): Int = -1
    override fun indexOf(element: Z?): Int = -1
    override fun containsAll(elements: Collection<Z?>): Boolean = false
    override fun contains(element: Z?): Boolean = false
}

class MyListS : MutableList<S> {
    override val size: Int get() = 1
    override fun clear() {}
    override fun addAll(elements: Collection<S>): Boolean = false
    override fun addAll(index: Int, elements: Collection<S>): Boolean = false
    override fun add(index: Int, element: S) {}
    override fun add(element: S): Boolean = false
    override fun get(index: Int): S = S("")
    override fun isEmpty(): Boolean = false
    override fun iterator(): MutableIterator<S> = TODO()
    override fun listIterator(): MutableListIterator<S> = TODO()
    override fun listIterator(index: Int): MutableListIterator<S> = TODO()
    override fun removeAt(index: Int): S = S("ok")
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<S> = TODO()
    override fun set(index: Int, element: S): S = element
    override fun retainAll(elements: Collection<S>): Boolean = false
    override fun removeAll(elements: Collection<S>): Boolean = false
    override fun remove(element: S): Boolean = false
    override fun lastIndexOf(element: S): Int = -1
    override fun indexOf(element: S): Int = -1
    override fun containsAll(elements: Collection<S>): Boolean = false
    override fun contains(element: S): Boolean = false
}

class MyListUInt : MutableList<UInt> {
    override val size: Int get() = 1
    override fun clear() {}
    override fun addAll(elements: Collection<UInt>): Boolean = false
    override fun addAll(index: Int, elements: Collection<UInt>): Boolean = false
    override fun add(index: Int, element: UInt) {}
    override fun add(element: UInt): Boolean = false
    override fun get(index: Int): UInt = 0u
    override fun isEmpty(): Boolean = false
    override fun iterator(): MutableIterator<UInt> = TODO()
    override fun listIterator(): MutableListIterator<UInt> = TODO()
    override fun listIterator(index: Int): MutableListIterator<UInt> = TODO()
    override fun removeAt(index: Int): UInt = 9u
    override fun subList(fromIndex: Int, toIndex: Int): MutableList<UInt> = TODO()
    override fun set(index: Int, element: UInt): UInt = element
    override fun retainAll(elements: Collection<UInt>): Boolean = false
    override fun removeAll(elements: Collection<UInt>): Boolean = false
    override fun remove(element: UInt): Boolean = false
    override fun lastIndexOf(element: UInt): Int = -1
    override fun indexOf(element: UInt): Int = -1
    override fun containsAll(elements: Collection<UInt>): Boolean = false
    override fun contains(element: UInt): Boolean = false
}

fun box(): String {
    val ls: MutableList<String> = MyListString()
    if (ls.removeAt(1) != "removed:1") return "fail: String"

    val lni: MutableList<Int?> = MyListNullInt()
    if (lni.removeAt(0) != 7 || lni.removeAt(1) != null) return "fail: Int?"

    val lg: MutableList<String> = MyListGeneric("G")
    if (lg.removeAt(0) != "G") return "fail: T"

    val lb: MutableList<String> = MyListBounded("B")
    if (lb.removeAt(0) != "B") return "fail: T:CharSequence"

    val ln: MutableList<List<String>> = MyListNested()
    if (ln.removeAt(0) != listOf("N")) return "fail: List<String>"

    val ll: MutableList<Long> = MyListLong()
    if (ll.removeAt(2) != 42L) return "fail: Long"

    val lit: MutableList<IT> = MyListIT()
    if (lit.removeAt(1).x != 11L) return "fail: IT"

    val li: MutableList<Int> = MyListInt()
    if (li.removeAt(2) != 42) return "fail: Int"

    val lz: MutableList<Z> = MyListZ()
    if (lz.removeAt(1).x != 11) return "fail: Z"

    val lnz: MutableList<Z?> = MyListNullZ()
    if (lnz.removeAt(0)?.x != 5 || lnz.removeAt(1)?.x != null) return "fail: Z?"

    val lvs: MutableList<S> = MyListS()
    if (lvs.removeAt(0).s != "ok") return "fail: S"

    val lu: MutableList<UInt> = MyListUInt()
    if (lu.removeAt(0) != 9u) return "fail: UInt"

    return "OK"
}

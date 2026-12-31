OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val text: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val value: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Anything(val value: Any)

class Scope {
    OPTIONAL_JVM_INLINE_ANNOTATION
    value class Nested(val value: Long)
}

class Unsigned : AbstractList<UInt>() {
    override val size: Int get() = 2
    override fun get(index: Int): UInt = index.toUInt() + 1u
}

class Longs : AbstractMutableList<ULong>() {
    override val size: Int get() = 1
    override fun add(index: Int, element: ULong) {}
    override fun get(index: Int): ULong = 5uL
    override fun set(index: Int, element: ULong): ULong = element
    override fun removeAt(index: Int): ULong = 6uL
}

class Names : AbstractMutableList<Name>() {
    override val size: Int get() = 1
    override fun add(index: Int, element: Name) {}
    override fun get(index: Int): Name = Name("a")
    override fun set(index: Int, element: Name): Name = element
    override fun removeAt(index: Int): Name = Name("b")
}

class MaybeNames : AbstractMutableList<Name?>() {
    override val size: Int get() = 1
    override fun add(index: Int, element: Name?) {}
    override fun get(index: Int): Name? = null
    override fun set(index: Int, element: Name?): Name? = element
    override fun removeAt(index: Int): Name? = null
}

class Counts : AbstractMutableList<Count>() {
    override val size: Int get() = 1
    override fun add(index: Int, element: Count) {}
    override fun get(index: Int): Count = Count(1)
    override fun set(index: Int, element: Count): Count = element
    override fun removeAt(index: Int): Count = Count(2)
}

class Anythings : AbstractMutableList<Anything>() {
    override val size: Int get() = 1
    override fun add(index: Int, element: Anything) {}
    override fun get(index: Int): Anything = Anything("a")
    override fun set(index: Int, element: Anything): Anything = element
    override fun removeAt(index: Int): Anything = Anything("b")
}

class Nesteds : AbstractMutableList<Scope.Nested>() {
    override val size: Int get() = 1
    override fun add(index: Int, element: Scope.Nested) {}
    override fun get(index: Int): Scope.Nested = Scope.Nested(1L)
    override fun set(index: Int, element: Scope.Nested): Scope.Nested = element
    override fun removeAt(index: Int): Scope.Nested = Scope.Nested(2L)
}

fun <T> check(items: List<T>, present: T, absent: T): Boolean =
    items.contains(present) && !items.contains(absent) &&
        items.indexOf(absent) == -1 && items.lastIndexOf(present) == items.size - 1

fun <T> removed(items: MutableList<T>): T = items.removeAt(0)

fun box(): String {
    if (!check(Unsigned(), 2u, 3u) || Unsigned().contains(4u)) return "Fail unsigned"
    if (!check(Longs(), 5uL, 6uL) || removed(Longs()) != 6uL) return "Fail longs"
    if (!check(Names(), Name("a"), Name("b"))) return "Fail names"
    if (removed(Names()).text != "b" || Names().removeAt(0).text != "b") return "Fail removed name"
    if (!check(MaybeNames(), null, Name("b")) || removed(MaybeNames()) != null) return "Fail maybe names"
    if (!check(Counts(), Count(1), Count(2)) || removed(Counts()).value != 2) return "Fail counts"
    if (!check(Anythings(), Anything("a"), Anything("b"))) return "Fail anythings"
    if (removed(Anythings()).value != "b") return "Fail removed anything"
    if (!check(Nesteds(), Scope.Nested(1L), Scope.Nested(2L))) return "Fail nested"
    if (removed(Nesteds()).value != 2L) return "Fail removed nested"
    return "OK"
}

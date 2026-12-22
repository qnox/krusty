OPTIONAL_JVM_INLINE_ANNOTATION value class Id(val v: Int)
OPTIONAL_JVM_INLINE_ANNOTATION value class Name(val s: String)

interface Store<T> {
    fun put(id: Id, value: T): String
    fun label(n: Name, value: T): String
    fun opt(n: Name?, value: T): String
    fun next(id: Id, value: T): Id
    fun wrap(id: Id, value: T): T
}

OPTIONAL_JVM_INLINE_ANNOTATION value class Shelf(val tag: String) : Store<Id> {
    override fun put(id: Id, value: Id): String = tag + id.v + ":" + value.v
    override fun label(n: Name, value: Id): String = tag + n.s + value.v
    override fun opt(n: Name?, value: Id): String = tag + (n?.s ?: "-") + value.v
    override fun next(id: Id, value: Id): Id = Id(id.v + value.v)
    override fun wrap(id: Id, value: Id): Id = Id(id.v * value.v)
}

class Rack(val tag: String) : Store<Name> {
    override fun put(id: Id, value: Name): String = tag + id.v + ":" + value.s
    override fun label(n: Name, value: Name): String = tag + n.s + value.s
    override fun opt(n: Name?, value: Name): String = tag + (n?.s ?: "-") + value.s
    override fun next(id: Id, value: Name): Id = Id(id.v + value.s.length)
    override fun wrap(id: Id, value: Name): Name = Name(value.s + id.v)
}

fun box(): String {
    val shelf: Store<Id> = Shelf("a")
    val rack: Store<Name> = Rack("b")
    val got = shelf.put(Id(1), Id(2)) + shelf.label(Name("x"), Id(3)) + shelf.opt(null, Id(4)) +
        shelf.next(Id(5), Id(6)).v + shelf.wrap(Id(2), Id(7)).v +
        rack.put(Id(8), Name("y")) + rack.label(Name("q"), Name("w")) + rack.opt(Name("e"), Name("r")) +
        rack.next(Id(1), Name("ab")).v + rack.wrap(Id(9), Name("k")).s
    return if (got == "a1:2ax3a-41114b8:ybqwber3k9") "OK" else got
}

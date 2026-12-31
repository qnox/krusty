@JvmInline
value class Anything(val value: Any)

open class Base<T> {
    var held: T? = null

    fun same(value: T): Any? = value

    open fun open(value: T, other: Int): Any? = value
}

interface Face<T> {
    fun inherited(value: T): Any? = value
}

open class Derived : Base<Anything>(), Face<Anything>

class Further : Derived()

class Generic<X> : Base<X>()

class Items : ArrayList<Anything>()

class Table : HashMap<Anything, Anything>()

fun kept(value: Any?, expected: Any): Char = if (value == expected) 'T' else 'F'

fun reads(read: () -> Any?, expected: Any): Char = try {
    kept(read(), expected)
} catch (e: ClassCastException) {
    'C'
}

fun box(): String {
    val a = Anything("a")
    val derived = Derived()
    val generic = Generic<Anything>()
    val items = Items()
    val table = Table()
    derived.held = a
    items.add(a)
    table.put(a, a)
    return "" +
        kept(derived.same(a), a) +
        kept(derived.open(a, 1), a) +
        kept(Further().same(a), a) +
        reads({ derived.inherited(a) }, a) +
        reads({ derived.held }, a) +
        reads({ items[0] }, a) +
        kept(items.contains(a), true) +
        reads({ table.get(a) }, a) +
        reads({ table.remove(a) }, a) +
        kept(generic.same(a), a) +
        kept((derived as Base<Anything>).same(a), a)
}

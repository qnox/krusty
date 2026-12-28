// A read of a value parameter carries the typealiases its declared type was written through, so a
// result inferred from the read keeps them.

typealias Names = ArrayList<String>
typealias Id = Int
typealias F = () -> Names

class Box<T>(val value: T) {
    fun content(): T = value
}

fun <T> same(value: T): T = value

fun <T> List<T>.head(): T = this[0]

fun plain(l: Names) = same(l)

fun nullable(l: Names?) = same(l)

fun primitive(x: Id) = same(x)

fun primitiveVararg(vararg x: Id) = same(x)

fun functionAlias(f: F) = same(f)

fun functionType(f: (Names) -> Names) = same(f)

fun element(l: List<Names>) = l.head()

fun member(b: Box<Names>) = b.content()

fun property(b: Box<Names>) = b.value

fun lambdaResult(l: Names) = { same(l) }

class Holder(val size: Int) {
    constructor(l: Names) : this(l.size)

    fun own(l: Names) = same(l)
}

fun box(): String {
    val names = Names()
    names.add("OK")
    val viaFunction = functionType { it }(names)
    if (functionAlias { names }() !== names || lambdaResult(names)() !== names) return "function"
    if (nullable(names) !== names || primitive(1) != 1) return "value"
    if (primitiveVararg(1, 2).size != 2 || Holder(names).size != 1) return "size"
    if (member(Box(names)) !== names || property(Box(names)) !== names) return "member"
    if (Holder(0).own(names) !== names || element(listOf(viaFunction)) !== names) return "element"
    return plain(names)[0]
}

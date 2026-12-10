import kotlin.reflect.KClass

interface Node

open class Base(val type: KClass<*>) {
    constructor(node: Node) : this(node::class)
}

class Sub : Base {
    constructor(node: Node) : super(node::class)
}

class Header(node: Node) : Base(node::class)

enum class Kind(val type: KClass<*>) {
    A(String::class),
    B(Int::class);

    constructor(node: Node) : this(node::class)
}

fun box(): String {
    val node = object : Node {}
    if (Base(node).type != node::class) return "fail secondary this"
    if (Sub(node).type != node::class) return "fail secondary super"
    if (Header(node).type != node::class) return "fail header"
    if (Kind.A.type != String::class || Kind.B.type != Int::class) return "fail enum"
    return "OK"
}

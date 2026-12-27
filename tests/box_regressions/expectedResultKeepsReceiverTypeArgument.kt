// An expected type never replaces a type argument the applied receiver already fixes, so an elvis
// right side keeps its receiver's argument and the two sides join.
class Serializer<T>(val name: String)

class Box<T : Any>(val name: String)

fun <T : Any> Box<T>.serializer(): Serializer<T> = Serializer(name)

fun star(box: Box<*>, other: Serializer<Any?>?): String {
    val serializer = other ?: box.serializer()
    return serializer.name
}

fun concrete(box: Box<String>, other: Serializer<Any?>?): String {
    val serializer = other ?: box.serializer()
    return serializer.name
}

fun box(): String {
    val result = star(Box<Int>("a"), null) + star(Box<Int>("x"), Serializer("b")) +
        concrete(Box("c"), null) + concrete(Box("x"), Serializer("d"))
    return if (result == "abcd") "OK" else result
}

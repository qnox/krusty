// A dependency body holds callable references to public generic functions, from the standard
// library and from the dependency itself, unbound and bound to a receiver. On Native and Wasm the
// body is lowered from the library's KLIB, where each reference's forwarding call carries the
// function's type arguments.
// WITH_STDLIB
// MODULE: lib
fun <T> identity(value: T): T = value

fun <T> pairOf(first: T, second: T): List<T> = listOf(first, second)

class Wrapper {
    fun <T> wrap(value: T): List<T> = listOf(value, value)
}

fun applyTo(function: (Int) -> Int, argument: Int): Int = function(argument)

// A generic function from the standard library whose type arguments the expected type binds.
fun groupedBy(keys: List<String>): Map<String, MutableList<Int>> {
    val groups = HashMap<String, MutableList<Int>>()
    for ((index, key) in keys.withIndex()) {
        groups.getOrPut(key, ::mutableListOf).add(index)
    }
    return groups
}

fun createdThroughReference(): Int {
    val maps = HashMap<String, HashMap<String, Int>>()
    maps.getOrPut("a", ::hashMapOf)["b"] = 7
    return maps.getValue("a").getValue("b")
}

// The reference's result is a subtype of the expected function type's result.
fun widenedResult(): Int {
    val maps = HashMap<String, MutableMap<String, Int>>()
    maps.getOrPut("a", ::hashMapOf)["b"] = 5
    val lists = HashMap<String, Collection<Int>>()
    lists.getOrPut("c", ::arrayListOf)
    return maps.getValue("a").getValue("b") + lists.size
}

// The value type is a map over star-projected class keys, as a registry of serializers keeps.
class Registry {
    private val byBase = HashMap<kotlin.reflect.KClass<*>, MutableMap<kotlin.reflect.KClass<*>, String>>()

    fun register(base: kotlin.reflect.KClass<*>, actual: kotlin.reflect.KClass<*>, name: String) {
        byBase.getOrPut(base, ::hashMapOf)[actual] = name
    }

    fun size(): Int = byBase.values.sumOf { it.size }
}

fun registered(): Int {
    val registry = Registry()
    registry.register(Any::class, String::class, "s")
    registry.register(Any::class, Int::class, "i")
    registry.register(Number::class, Int::class, "n")
    return registry.size()
}

// The enclosing function is generic and its type parameter appears in the arguments.
fun <Base : Any> registerIn(
    registry: MutableMap<kotlin.reflect.KClass<*>, MutableMap<kotlin.reflect.KClass<*>, String>>,
    base: kotlin.reflect.KClass<Base>,
    actual: kotlin.reflect.KClass<out Base>,
    name: String,
) {
    registry.getOrPut(base, ::hashMapOf)[actual] = name
}

fun registeredGenerically(): Int {
    val registry = HashMap<kotlin.reflect.KClass<*>, MutableMap<kotlin.reflect.KClass<*>, String>>()
    registerIn(registry, Number::class, Int::class, "i")
    registerIn(registry, Number::class, Long::class, "l")
    registerIn(registry, Any::class, String::class, "s")
    return registry.values.sumOf { it.size }
}

// The reference is passed to a function that is not inline, so it stays a function value.
fun <T> produce(factory: () -> T): T = factory()

fun producedThroughReference(): Int {
    val map: MutableMap<String, Int> = produce<MutableMap<String, Int>>(::hashMapOf)
    map["k"] = 11
    val list: MutableList<String> = produce<MutableList<String>>(::mutableListOf)
    list.add("v")
    return map.getValue("k") + list.size
}

fun ownGeneric(): String {
    val ints: (Int) -> Int = ::identity
    val strings: (String) -> String = ::identity
    val pairs: (String, String) -> List<String> = ::pairOf
    return "${ints(4)}${strings("s")}${pairs("x", "y")}"
}

fun boundGeneric(): String {
    val wrap: (String) -> List<String> = Wrapper()::wrap
    return wrap("w").toString() + applyTo(::identity, 9)
}

// MODULE: main(lib)
fun box(): String {
    if (groupedBy(listOf("a", "b", "a")).toString() != "{a=[0, 2], b=[1]}") return "grouped: ${groupedBy(listOf("a", "b", "a"))}"
    if (createdThroughReference() != 7) return "created: ${createdThroughReference()}"
    if (widenedResult() != 6) return "widened: ${widenedResult()}"
    if (registered() != 3) return "registered: ${registered()}"
    if (registeredGenerically() != 3) return "generic registry: ${registeredGenerically()}"
    if (producedThroughReference() != 12) return "produced: ${producedThroughReference()}"
    if (ownGeneric() != "4s[x, y]") return "own: ${ownGeneric()}"
    if (boundGeneric() != "[w, w]9") return "bound: ${boundGeneric()}"
    return "OK"
}

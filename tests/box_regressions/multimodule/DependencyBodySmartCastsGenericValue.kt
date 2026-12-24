// A library body that smart casts a generic `T : Any` property or a `T?` parameter after a null
// test passes it where `Any` is expected. kotlinc serializes both reads bare, with no cast, so a
// Native or Wasm body lowered from the KLIB must apply the null test itself.
// MODULE: lib
class Gen<T : Any>(val value: T?)

fun describe(any: Any): Int = 1

fun <T : Any> Gen<T>.readProperty(): Int {
    if (value != null) return describe(value)
    return 0
}

fun <T : Any> readParameter(value: T?): Int {
    if (value != null) return describe(value)
    return 0
}

// MODULE: main(lib)
fun box(): String {
    val results = listOf(
        Gen(7).readProperty(),
        Gen<Int>(null).readProperty(),
        readParameter("x"),
        readParameter<String>(null),
    )
    return if (results == listOf(1, 0, 1, 0)) "OK" else results.toString()
}

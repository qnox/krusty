inline fun <reified T> shadowedByParameter(T: String) = T::class

class Holder<T>(val T: String) {
    fun shadowedByProperty() = T::class
}

fun box(): String {
    if (shadowedByParameter<Int>("x") != String::class) return "reified type parameter shadowed by a parameter"
    if (Holder<Int>("x").shadowedByProperty() != String::class) return "type parameter shadowed by a property"
    return "OK"
}

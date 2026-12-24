// WITH_REFLECT

import kotlin.reflect.typeOf

private class Parameter<T> {
    fun original() = typeOf<List<T>>()
    fun nonNullArgument() = typeOf<List<T & Any>>()
    fun nullableArgument() = typeOf<List<T?>>()
}

private fun <T> independentParameter() = typeOf<List<T>>()

fun box(): String {
    val parameter = Parameter<String?>()
    val described = parameter.nonNullArgument()
    if (described.toString() != "kotlin.collections.List<T>") return described.toString()
    if (described != parameter.original()) return "definitely non-null identity"
    if (described == parameter.nullableArgument()) return "nullable argument identity"
    if (described == independentParameter<String?>()) return "declaring owner identity"
    return "OK"
}

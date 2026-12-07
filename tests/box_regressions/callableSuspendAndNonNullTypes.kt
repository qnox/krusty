// WITH_REFLECT
// TARGET_BACKEND: JVM_IR, NATIVE
// PLATFORM-SPECIFIC: kotlinc-wasm does not expose KCallable.returnType.

import kotlin.reflect.KClass
import kotlin.reflect.KFunction0
import kotlin.reflect.typeOf

private fun suspendResult(): suspend (Int) -> String = error("reflection invoked the function")

private class Parameter<T> {
    fun nonNullArgument() = typeOf<List<T & Any>>()
}

fun box(): String {
    val reference: KFunction0<suspend (Int) -> String> = ::suspendResult
    val result = reference.returnType
    val classifier = result.classifier as KClass<*>
    val name = classifier.simpleName
    if (result.isMarkedNullable || (name != "Function2" && name != "SuspendFunction1")) return "suspend result"
    val nonNullArgument = Parameter<String?>().nonNullArgument().toString()
    return if (nonNullArgument == "kotlin.collections.List<T>") "OK" else nonNullArgument
}

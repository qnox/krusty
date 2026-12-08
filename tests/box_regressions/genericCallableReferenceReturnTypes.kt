// WITH_REFLECT
// TARGET_BACKEND: JVM_IR, NATIVE
// PLATFORM-SPECIFIC: kotlinc-wasm does not expose KCallable.returnType.

import kotlin.reflect.KFunction1
import kotlin.reflect.KTypeParameter
import kotlin.reflect.typeOf

private fun <T : CharSequence> echo(value: T): T = value
private fun <T : CharSequence> another(value: T): T = value
private fun <T : CharSequence> nullable(value: T): T? = value

private class Container<out T>(private val value: T) {
    fun read(): T = value
}

fun box(): String {
    val echo: KFunction1<String, String> = ::echo
    val another: KFunction1<String, String> = ::another
    val nullable: KFunction1<String, String?> = ::nullable
    val parameter = echo.returnType.classifier as KTypeParameter
    if (parameter.name != "T" || parameter.isReified) return "declaration metadata"
    if (parameter.upperBounds.single() != typeOf<CharSequence>()) return "explicit bound"
    if (parameter == another.returnType.classifier) return "colliding declarations"
    if (echo.returnType.isMarkedNullable || !nullable.returnType.isMarkedNullable) return "nullability"
    val member = Container("OK")::read
    val classParameter = member.returnType.classifier as KTypeParameter
    if (classParameter.upperBounds.single() != typeOf<Any?>()) return "implicit bound"
    return echo(member())
}

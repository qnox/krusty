import kotlin.reflect.KClass

class ExceptionDescriptor<T : Throwable>(val type: KClass<out T>)

fun box(): String {
    val x: List<ExceptionDescriptor<*>> = listOf(ExceptionDescriptor(IllegalStateException::class))
    val a: MutableList<Class<out Throwable>> = x.mapTo(mutableListOf()) { it.type.java }.also { _ -> }
    return if (a.single() == IllegalStateException::class.java) "OK" else "FAIL $a"
}

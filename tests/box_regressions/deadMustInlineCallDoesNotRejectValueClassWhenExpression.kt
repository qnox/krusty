
OPTIONAL_JVM_INLINE_ANNOTATION
value class Foo<T : Any>(val value: T)

fun <T : Any, R : Any> transform(value: Foo<T>): Foo<R> =
    when {
        true -> value as Foo<R>
        else -> TODO()
    }

fun box(): String {
    val transformed = transform<Int, Number>(Foo(42))
    return if (transformed.value is Number) "OK" else "Fail"
}

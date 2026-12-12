@file:OptIn(kotlin.ExperimentalUnsignedTypes::class)

import kotlin.reflect.KClass

annotation class Literals(
    val signed: KClass<*>,
    val unsigned: KClass<*>,
    val bytes: KClass<*>,
    val shorts: KClass<*>,
    val longs: KClass<*>,
    val bare: KClass<*>,
)

@Literals(
    IntArray::class,
    UIntArray::class,
    UByteArray::class,
    UShortArray::class,
    ULongArray::class,
    Array::class,
)
class Marked

fun box(): String {
    Marked()
    return "OK"
}

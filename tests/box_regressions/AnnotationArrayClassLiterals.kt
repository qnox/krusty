@file:OptIn(kotlin.ExperimentalUnsignedTypes::class)

import kotlin.reflect.KClass

annotation class Literals(
    val signed: KClass<*>,
    val boxed: KClass<*>,
    val unsigned: KClass<*>,
    val wrappedUnsigned: KClass<*>,
    val nestedUnsigned: KClass<*>,
    val bytes: KClass<*>,
    val shorts: KClass<*>,
    val longs: KClass<*>,
    val nestedSigned: KClass<*>,
    val bare: KClass<*>,
)

@Literals(
    IntArray::class,
    Array<Int>::class,
    UIntArray::class,
    Array<UInt>::class,
    Array<UIntArray>::class,
    UByteArray::class,
    UShortArray::class,
    ULongArray::class,
    Array<IntArray>::class,
    Array::class,
)
class Marked

fun box(): String {
    Marked()
    return "OK"
}

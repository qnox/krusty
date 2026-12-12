// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: kotlinc for Wasm rejects `Array<T>::class` ("only classes are allowed on the
// left-hand side of a class literal"), so this whole program is a JVM fixture.
// AnnotationArrayClassLiteralsPortable.kt keeps every literal the other targets accept.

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

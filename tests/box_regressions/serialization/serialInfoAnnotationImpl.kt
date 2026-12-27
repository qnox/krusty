// WITH_STDLIB
// WITH_SERIALIZATION
package demo.serialimpl

import kotlin.reflect.KClass
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.InheritableSerialInfo
import kotlinx.serialization.SerialInfo

enum class Mode { A, B }

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
@Target(AnnotationTarget.CLASS)
annotation class Wide(
    val n: Int,
    val big: Long,
    val names: Array<String> = [],
    val kind: KClass<*> = Any::class,
    val mode: Mode = Mode.A,
)

@OptIn(ExperimentalSerializationApi::class)
@InheritableSerialInfo
@Target(AnnotationTarget.CLASS)
annotation class Inherited(val label: String)

// The default is evaluated in the `Impl`, so its construction's implementation lives there.
annotation class Leaf(val x: Int = 1)

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
@Target(AnnotationTarget.CLASS)
annotation class Branch(val leaf: Leaf = Leaf())

class Outer {
    @OptIn(ExperimentalSerializationApi::class)
    @SerialInfo
    @Target(AnnotationTarget.PROPERTY)
    annotation class Nested
}

fun box(): String = "OK"

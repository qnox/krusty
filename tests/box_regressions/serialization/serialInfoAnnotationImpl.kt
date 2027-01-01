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

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
annotation class Named(val name: String = "x")

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
annotation class Holding(val named: Named = Named("q"), val n: Int = 3)

// A value-class member makes the constructor private, so it states no parameter nullability.
@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
annotation class Counted(val count: UInt = 1u, val name: String = "n", val tags: Array<String> = [])

class Outer {
    @OptIn(ExperimentalSerializationApi::class)
    @SerialInfo
    @Target(AnnotationTarget.PROPERTY)
    annotation class Nested
}

@OptIn(ExperimentalSerializationApi::class)
fun box(): String {
    val nested = Holding().named.name + Branch().leaf.x + Branch(Leaf(2)).leaf.x
    val wide = "${Counted().count}${Counted(2u).count}${Counted(name = "m").name}"
    return if (nested == "q12" && wide == "12m") "OK" else "$nested $wide"
}

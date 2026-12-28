// A serial-info annotation a dependency declares is constructed through that dependency's
// constructor, so the elements an application leaves out take the dependency's defaults.
// WITH_STDLIB
// WITH_SERIALIZATION
// MODULE: lib
package demo.infolib

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialInfo

enum class Mode { PLAIN, FANCY }

annotation class Leaf(val x: Int = 7)

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
@Target(AnnotationTarget.CLASS, AnnotationTarget.PROPERTY)
annotation class Shape(
    val size: Int,
    val label: String = "plain",
    val mode: Mode = Mode.PLAIN,
    val leaf: Leaf = Leaf(),
)

// MODULE: main(lib)
import demo.infolib.Leaf
import demo.infolib.Mode
import demo.infolib.Shape
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.Serializable

@Serializable
class Holder(
    @Shape(1) val first: Int,
    @Shape(2, "given", Mode.FANCY, Leaf()) val second: Int,
)

@OptIn(ExperimentalSerializationApi::class)
fun box(): String {
    val descriptor = Holder.serializer().descriptor
    val result = (0..1).joinToString(";") { index ->
        val shape = descriptor.getElementAnnotations(index).single() as Shape
        "${shape.size}${shape.label}${shape.mode}${shape.leaf.x}"
    }
    return if (result == "1plainPLAIN7;2givenFANCY7") "OK" else result
}

// WITH_STDLIB
// WITH_SERIALIZATION
// FILE: annotations.kt
package demo.sibling

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialInfo

enum class Kind { PLAIN, FANCY }

annotation class Leaf(val tag: String = "leaf", val kind: Kind = Kind.FANCY)

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
@Target(AnnotationTarget.CLASS, AnnotationTarget.PROPERTY)
annotation class Info(
    val name: String,
    val count: Int = 7,
    val small: Byte = 3,
    val letter: Char = 'k',
    val type: kotlin.reflect.KClass<*> = String::class,
    val tags: Array<String> = ["a", "b"],
    val leaf: Leaf = Leaf(),
)

@OptIn(ExperimentalSerializationApi::class)
fun render(annotations: List<Annotation>): String =
    annotations.filterIsInstance<Info>().joinToString {
        "${it.name} ${it.count} ${it.small} ${it.letter} " +
            "${it.type.simpleName} ${it.tags.joinToString("")} ${it.leaf.tag} ${it.leaf.kind}"
    }

// FILE: box.kt
package demo.sibling

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.Serializable

@Serializable
@Info("class")
class Holder(
    @Info("first") val first: Int,
    @Info("second", count = 1, tags = [], leaf = Leaf("x", Kind.PLAIN)) val second: Int,
)

@OptIn(ExperimentalSerializationApi::class)
fun box(): String {
    val descriptor = Holder.serializer().descriptor
    val result = listOf(
        render(descriptor.annotations),
        render(descriptor.getElementAnnotations(0)),
        render(descriptor.getElementAnnotations(1)),
    ).joinToString(";")
    val expected = "class 7 3 k String ab leaf FANCY;" +
        "first 7 3 k String ab leaf FANCY;" +
        "second 1 3 k String  x PLAIN"
    return if (result == expected) "OK" else result
}

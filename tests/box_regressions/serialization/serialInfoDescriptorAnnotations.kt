// WITH_STDLIB
// WITH_SERIALIZATION
package demo.serialdescriptor

import kotlin.reflect.KClass
import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.SerialInfo
import kotlinx.serialization.Serializable

enum class Mode { PLAIN, FANCY }

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
@Target(AnnotationTarget.CLASS, AnnotationTarget.PROPERTY)
annotation class Note(val text: String)

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
@Target(AnnotationTarget.CLASS, AnnotationTarget.PROPERTY)
annotation class Shape(
    val size: Int,
    val tags: Array<String> = [],
    val mode: Mode = Mode.PLAIN,
    val kind: KClass<*> = Any::class,
)

@Serializable
@Note("class")
class Holder(
    @Note("first") val first: Int,
    val second: String,
    @Note("third") @Shape(3, ["a", "b"], Mode.FANCY, String::class) val third: Long,
    @Shape(4) val fourth: Boolean,
)

@OptIn(ExperimentalSerializationApi::class)
private fun render(annotations: List<Annotation>): String =
    annotations.joinToString(",") {
        when (it) {
            is Note -> it.text
            is Shape -> "${it.size}${it.tags.joinToString("")}${it.mode}${it.kind == String::class}"
            else -> "other"
        }
    }

@OptIn(ExperimentalSerializationApi::class)
fun box(): String {
    val descriptor = Holder.serializer().descriptor
    val result = listOf(
        render(descriptor.annotations),
        render(descriptor.getElementAnnotations(0)),
        render(descriptor.getElementAnnotations(1)),
        render(descriptor.getElementAnnotations(2)),
        render(descriptor.getElementAnnotations(3)),
    ).joinToString(";")
    return if (result == "class;first;;third,3abFANCYtrue;4PLAINfalse") "OK" else result
}

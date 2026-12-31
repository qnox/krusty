// WITH_STDLIB
// WITH_SERIALIZATION
// FILE: tags.kt
package demo.sourced

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.MetaSerializable
import kotlinx.serialization.SerialInfo

@OptIn(ExperimentalSerializationApi::class)
@MetaSerializable
@Retention(AnnotationRetention.SOURCE)
@Target(AnnotationTarget.CLASS)
annotation class Route(val path: String)

@OptIn(ExperimentalSerializationApi::class)
@SerialInfo
@Retention(AnnotationRetention.SOURCE)
@Target(AnnotationTarget.CLASS, AnnotationTarget.PROPERTY)
annotation class Tag(val text: String)

@Route("/items")
@Tag("kind")
class Item(@Tag("id") val id: Int)

@OptIn(ExperimentalSerializationApi::class)
fun tags(annotations: List<Annotation>): String =
    annotations.joinToString {
        when (it) {
            is Route -> "route " + it.path
            is Tag -> "tag " + it.text
            else -> "?"
        }
    }

@OptIn(ExperimentalSerializationApi::class)
fun seen(): String {
    val item = Item.serializer().descriptor
    return listOf(
        tags(item.annotations),
        tags(item.getElementAnnotations(0)),
    ).joinToString(";")
}

// FILE: main.kt
import demo.sourced.seen

fun box(): String {
    val result = seen()
    return if (result == "route /items, tag kind;tag id") "OK" else result
}

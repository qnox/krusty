// WITH_STDLIB
// WITH_SERIALIZATION
// FILE: resource.kt
package demo.metaser

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.MetaSerializable

@OptIn(ExperimentalSerializationApi::class)
@MetaSerializable
@Target(AnnotationTarget.CLASS)
annotation class Resource(val path: String)

@OptIn(ExperimentalSerializationApi::class)
@MetaSerializable
@Target(AnnotationTarget.CLASS)
annotation class BoxResource(val path: String)

@OptIn(ExperimentalSerializationApi::class)
@MetaSerializable
@Target(AnnotationTarget.CLASS)
annotation class HolderResource(val path: String)

@OptIn(ExperimentalSerializationApi::class)
fun path(annotations: List<Annotation>): String =
    annotations.joinToString {
        when (it) {
            is Resource -> it.path
            is BoxResource -> it.path
            is HolderResource -> it.path
            else -> "?"
        }
    }

// FILE: box.kt
package demo.metaser

import kotlinx.serialization.ExperimentalSerializationApi
import kotlinx.serialization.Serializable
import kotlinx.serialization.serializer
import kotlinx.serialization.builtins.serializer

@Resource("/plain")
class Plain(val x: Int, val y: String)

@BoxResource("/generic")
class Boxed<T>(val value: T)

@HolderResource("/nested")
class Holder(val plain: Plain, val boxed: Boxed<Int>, val all: List<Plain>)

@Serializable
class Wrapper(val plain: Plain)

@OptIn(ExperimentalSerializationApi::class)
fun box(): String {
    val plain = Plain.serializer().descriptor
    val boxed = Boxed.serializer(Int.serializer()).descriptor
    val holder = Holder.serializer().descriptor
    val wrapper = Wrapper.serializer().descriptor
    val reified = serializer<Plain>().descriptor
    val result = listOf(
        "${plain.serialName} ${plain.elementsCount} ${path(plain.annotations)}",
        "${boxed.serialName} ${boxed.getElementDescriptor(0).serialName} ${path(boxed.annotations)}",
        "${holder.getElementDescriptor(0).serialName} ${holder.getElementDescriptor(1).serialName}",
        holder.getElementDescriptor(2).getElementDescriptor(0).serialName,
        wrapper.getElementDescriptor(0).serialName,
        reified.serialName,
    ).joinToString(";")
    val expected = "demo.metaser.Plain 2 /plain;" +
        "demo.metaser.Boxed kotlin.Int /generic;demo.metaser.Plain demo.metaser.Boxed;" +
        "demo.metaser.Plain;demo.metaser.Plain;demo.metaser.Plain"
    return if (result == expected) "OK" else result
}

// WITH_STDLIB

@Target(AnnotationTarget.TYPEALIAS)
@Retention(AnnotationRetention.SOURCE)
annotation class OnlySource

@Target(AnnotationTarget.TYPEALIAS)
@Retention(AnnotationRetention.BINARY)
annotation class OnlyBinary

@Target(AnnotationTarget.TYPEALIAS)
annotation class Tag(val label: String = "tag", val weight: Int = 1)

class Box<T>(val value: T)

@OnlySource
typealias SourceBox = Box<String>

@OnlyBinary
typealias BinaryBox = Box<String>

@Tag("generic", 3)
typealias GenericBox<T> = Box<T>

@Tag
private typealias PrivateBox = Box<String>

@Tag("internal")
internal typealias InternalBox = Box<String>

fun between(): Int = 1

val marker: Int = 2

@OnlySource
@Tag
typealias BothBox = Box<String>

fun box(): String {
    val boxes: List<Box<*>> = listOf(
        SourceBox("a"),
        BinaryBox("b"),
        GenericBox(1),
        PrivateBox("c"),
        InternalBox("d"),
        BothBox("e"),
    )
    val values = boxes.map { it.value.toString() }
    return if (values == listOf("a", "b", "1", "c", "d", "e") && between() + marker == 3) "OK" else "fail"
}

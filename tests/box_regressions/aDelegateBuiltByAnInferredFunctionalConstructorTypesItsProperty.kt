
import kotlin.properties.ReadOnlyProperty

class Level(val name: String) {
    fun mergeWith(other: Level) = Level(name + other.name)
}

internal fun level(name: String, config: StringBuilder.() -> Unit) =
    ReadOnlyProperty<Any?, Level> { _, _ ->
        val builder = StringBuilder(name)
        config(builder)
        Level(builder.toString())
    }

val first by level("O") {}
val second by level("K") {}
val merged = first.mergeWith(second)

fun box(): String = merged.name

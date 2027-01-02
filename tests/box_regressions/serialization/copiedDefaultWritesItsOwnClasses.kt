// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.Serializable
import kotlinx.serialization.Transient

fun keep(block: suspend () -> Unit, value: Int): Int = if (block.hashCode() != 0) value else 0

@Serializable
class Box(
    @Transient val block: suspend () -> Unit = {},
    val number: Int = run {
        val one = { 1 }
        one()
    },
    val held: Int = keep({}, 2),
) {
    val mapped: Int = listOf(1).map { it }.size
}

fun box(): String {
    val box = Box()
    return if (box.number + box.held + box.mapped == 4) "OK" else "fail"
}

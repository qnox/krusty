// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.Serializable
import kotlinx.serialization.SerialName

@Serializable
enum class Color { Red, Green }

@Serializable
enum class Named { @SerialName("one") First, Second }

// An enum's serializer is built from the runtime over the constants and their serial names.
fun box(): String {
    val color = Color.serializer().descriptor
    val named = Named.serializer().descriptor
    val names = listOf(
        color.serialName,
        color.getElementName(1),
        named.getElementName(0),
        named.getElementName(1),
    )
    val expected = listOf("Color", "Green", "one", "Second")
    return if (names == expected) "OK" else "FAIL $names"
}

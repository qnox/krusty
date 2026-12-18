import kotlin.text.indices as positions

fun box(): String {
    val property = String::positions
    return if (property.name == "indices") "OK" else "fail: ${property.name}"
}

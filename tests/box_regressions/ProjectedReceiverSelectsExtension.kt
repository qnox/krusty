class ProjectedReceiver<T>(val value: T)

private val ProjectedReceiver<String>.marker: String get() = "string"
private val Any.marker: String get() = "any"

private fun star(value: ProjectedReceiver<*>): String = value.marker
private fun exact(value: ProjectedReceiver<String>): String = value.marker

fun box(): String {
    if (star(ProjectedReceiver(1)) != "any") return "star-projected receiver"
    if (exact(ProjectedReceiver("text")) != "string") return "concrete receiver"
    return "OK"
}

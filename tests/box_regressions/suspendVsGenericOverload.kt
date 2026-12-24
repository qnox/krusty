fun select(block: suspend () -> String): String = "suspend"

@Suppress("UNCHECKED_CAST")
fun <T> select(block: () -> String): T = "regular" as T

suspend fun value(): String = ""

fun box(): String {
    val plain: String = select { "" }
    if (plain != "suspend") return plain

    val suspended: String = select { value() }
    if (suspended != "suspend") return suspended

    val explicit = select<String> { "" }
    return if (explicit == "regular") "OK" else explicit
}

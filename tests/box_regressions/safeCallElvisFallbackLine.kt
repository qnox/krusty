
class Input(val name: String?)
fun endpoints(input: Input): List<String> =
    input.name?.trim()?.let { name ->
        listOf("https://$name")
    } ?: emptyList()

fun box(): String {
    if (endpoints(Input(null)).isNotEmpty()) return "missing null fallback"
    if (endpoints(Input("  example.test  ")) != listOf("https://example.test")) {
        return "missing trimmed endpoint"
    }
    if (endpoints(Input("   ")) != listOf("https://")) return "missing blank endpoint"
    return "OK"
}

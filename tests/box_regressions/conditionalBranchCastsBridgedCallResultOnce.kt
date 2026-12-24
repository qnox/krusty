// A conditional whose branches produce the consumer's type casts a bridged call's result once, to
// what the consumer needs, not to the call's own type and then to the consumer's.
fun interpolate(value: String, env: Map<String, String>): String =
    Regex("x").replace(value) { match ->
        if (match.value == "x") {
            env.getOrDefault("a", "d")
        } else {
            env["b"] ?: throw IllegalArgumentException("missing")
        }
    }

fun pick(flag: Boolean, env: Map<String, String>): CharSequence =
    if (flag) env.getOrDefault("a", "d") else "other"

fun box(): String {
    if (interpolate("x", mapOf("a" to "A")) != "A") return "interpolate"
    if (interpolate("x", mapOf()) != "d") return "default"
    if (pick(true, mapOf("a" to "A")).toString() != "A") return "pick"
    if (pick(false, mapOf()).toString() != "other") return "other"
    return "OK"
}

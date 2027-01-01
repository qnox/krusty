class Builder {
    val parts = ArrayList<String>()

    fun add(format: String, vararg arguments: Any?): Builder {
        parts.add(format + arguments.joinToString())
        return this
    }
}

class Schema(val name: String)

// A statement `?.let` whose lambda ends in a call returning a value: kotlinc joins that value with
// the null path and pops it after, and its pop propagation moves the pop back onto the call, ahead
// of the inline frame's closing line.
fun generate(builder: Builder, schemas: Map<String, Schema>, key: String, indent: String) {
    builder.add("first")

    schemas[key]?.name?.let { schemaName ->
        builder.add(
            "$indent    schema = %T.toResourceSchema(),\n",
            schemaName,
        )
    }

    builder.add("last")
}

fun box(): String {
    val builder = Builder()
    generate(builder, mapOf("a" to Schema("known")), "a", "  ")
    generate(builder, mapOf("a" to Schema("known")), "b", "  ")
    if (builder.parts.size != 5) return "fail count: ${builder.parts.size}"
    if (!builder.parts[1].endsWith("known")) return "fail value: ${builder.parts[1]}"
    return "OK"
}

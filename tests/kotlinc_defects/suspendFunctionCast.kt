fun erase(value: Any): Any = value

fun box(): String {
    val ordinary = erase { value: Int -> "$value" }
    return try {
        val cast = ordinary as (suspend () -> String)
        if (cast === ordinary) "cast" else "copied"
    } catch (e: ClassCastException) {
        "rejected"
    }
}

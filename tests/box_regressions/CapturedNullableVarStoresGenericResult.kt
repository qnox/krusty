interface Task {
    fun run()
}

fun first(values: List<Int>): Int? {
    var found: Int? = null
    val remember = { found = values[0] }
    remember()
    return found
}

fun unwrapped(result: Result<Int>): Int? {
    var found: Int? = null
    val remember = { found = result.getOrThrow() }
    remember()
    return found
}

fun inlined(result: Result<Int>): Int? {
    var found: Int? = null
    run { found = result.getOrThrow() }
    return found
}

fun inObject(result: Result<Int>): Int? {
    var found: Int? = null
    val holder = object : Task {
        override fun run() {
            found = result.getOrThrow()
        }
    }
    holder.run()
    return found
}

fun box(): String {
    val ok = Result.success(7)
    if (first(listOf(3)) != 3) return "list"
    if (unwrapped(ok) != 7) return "lambda"
    if (inlined(ok) != 7) return "inline"
    if (inObject(ok) != 7) return "object"
    return "OK"
}

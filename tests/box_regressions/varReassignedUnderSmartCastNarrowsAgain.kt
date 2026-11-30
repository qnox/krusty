// A `var` written below a smart cast reads at the written value's type, and a later null check on
// it narrows again: in the branch, after an early return, and inside the branch that proved it.
fun nothing(): Int? = null

fun fortyTwo(): Int? = 42

fun inBranch(next: () -> Int?): String {
    var value: Int? = 40
    if (value == null) return "first null"
    value = next()
    if (value != null) {
        val proven: Int = value
        return "branch $proven"
    }
    return "null"
}

fun afterEarlyReturn(next: () -> Int?): String {
    var value: Int? = 40
    if (value == null) return "first null"
    value = next()
    if (value == null) return "null"
    val proven: Int = value
    return "return $proven"
}

fun insideProvingBranch(next: () -> Int?): String {
    var value: Int? = 40
    if (value != null) {
        value = next()
        if (value != null) {
            val proven: Int = value
            return "inner $proven"
        }
    }
    return "null"
}

fun box(): String {
    if (inBranch(::nothing) != "null" || inBranch(::fortyTwo) != "branch 42") return "FAIL branch"
    if (afterEarlyReturn(::nothing) != "null") return "FAIL return null"
    if (afterEarlyReturn(::fortyTwo) != "return 42") return "FAIL return"
    if (insideProvingBranch(::nothing) != "null") return "FAIL inner null"
    if (insideProvingBranch(::fortyTwo) != "inner 42") return "FAIL inner"
    return "OK"
}

var count = 0

fun branchValue(flag: Boolean): Any {
    val v: Any = when {
        flag -> run { count = 1 }
        else -> "x"
    }
    return v
}

fun bracedBranchValue(flag: Boolean): Any {
    val v: Any = when {
        flag -> {
            run { count = 2 }
        }
        else -> "x"
    }
    return v
}

fun box(): String {
    if (branchValue(true) != Unit || count != 1) return "Fail 1"
    if (branchValue(false) != "x") return "Fail 2"
    if (bracedBranchValue(true) != Unit || count != 2) return "Fail 3"
    return if (bracedBranchValue(false) == "x") "OK" else "Fail 4"
}

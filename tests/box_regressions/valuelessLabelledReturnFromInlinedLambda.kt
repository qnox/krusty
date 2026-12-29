var skip = false

fun bodyValue() = run {
    if (skip) {
        return@run
    }
    "a"
}

fun declaredValue(): Any? = run {
    if (skip) {
        return@run
    }
    "a"
}

fun mapped() = listOf("a").map {
    if (skip) {
        return@map
    } else it
}

fun box(): String {
    for (round in 0..1) {
        skip = round == 1
        if (bodyValue() != Unit) return "fail 1"
        if (declaredValue() != Unit) return "fail 2"
        if (mapped()[0] != Unit) return "fail 3"
        val thenValue = listOf("a").map {
            if (!skip) it else {
                return@map
            }
        }
        if (thenValue[0] != Unit) return "fail 4"
        val whenValue = listOf("a").map {
            when {
                skip -> {
                    return@map
                }
                else -> it
            }
        }
        if (whenValue[0] != Unit) return "fail 5"
        val ownLabel = run label@{
            run label@{
                if (skip) {
                    return@label
                }
            }
            "outer"
        }
        if (ownLabel != "outer") return "fail 6"
    }
    return "OK"
}

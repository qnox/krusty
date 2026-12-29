fun early(c: Boolean, s: String?, log: StringBuilder) {
    s?.let {
        if (c) return@let
    }
    log.append("a")
}

fun plain(c: Boolean, s: String, log: StringBuilder) {
    s.let {
        if (c) return@let
    }
    run {
        if (c) return@run
    }
    listOf(1, 2).forEach {
        if (c) return@forEach
    }
    log.append("b")
}

fun withWork(c: Boolean, s: String, log: StringBuilder) {
    s.let {
        if (c) return@let
        log.append("w")
    }
}

fun box(): String {
    val log = StringBuilder()
    early(true, "x", log)
    early(false, "x", log)
    early(false, null, log)
    plain(true, "x", log)
    plain(false, "x", log)
    withWork(true, "x", log)
    withWork(false, "x", log)
    return if (log.toString() == "aaabbw") "OK" else log.toString()
}

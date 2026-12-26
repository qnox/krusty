fun box(): String {
    val log = StringBuilder()
    var n = 0
    while (true) {
        n++
        val q: Int? = if (n < 6) n else null
        q?.let {
            if (it == 2) continue
            if (it == 5) break
            log.append(it)
        }
        if (q == null) return "fail"
    }
    return if (log.toString() == "134") "OK" else log.toString()
}

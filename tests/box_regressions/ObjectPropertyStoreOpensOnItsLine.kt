object M {
    var a: String = ""
    var b: String = ""
    var c: String = ""

    fun register(sb: StringBuilder) {
        a =
            sb
                .append("one")
                .append("two")
                .toString()
        b =
            sb
                .append("three")
                .append("four")
                .toString()
        c =
            sb
                .append("five")
                .toString()
    }
}

fun box(): String {
    M.register(StringBuilder())
    return if (M.c.isNotEmpty()) "OK" else "FAIL"
}

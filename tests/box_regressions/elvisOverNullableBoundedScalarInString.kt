// The literal fallback of an elvis over a value of a scalar-bounded type parameter is the scalar,
// wherever nothing else gives the elvis a type.
fun <T : Int?> kept(x: T): String {
    val value = x ?: 7
    return "$value"
}

fun <T : Int> fromNullable(x: T?) = "${x ?: 7}"

fun <T : Int?> shown(x: T) = "${x ?: 7}"

fun <T : Long?> shownLong(x: T) = "<${x ?: 7L}>"

fun <T : Boolean?> shownBoolean(x: T) = "${x ?: true}!"

fun box(): String {
    if (kept(null as Int?) != "7" || fromNullable(null as Int?) != "7" || fromNullable(2) != "2") return "value"
    if (shown(null as Int?) != "7" || shown(2) != "2") return "int"
    if (shownLong(null as Long?) != "<7>" || shownLong(2L) != "<2>") return "long"
    if (shownBoolean(null as Boolean?) != "true!" || shownBoolean(false) != "false!") return "boolean"
    return "OK"
}

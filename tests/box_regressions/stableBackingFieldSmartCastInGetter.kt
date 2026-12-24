val top: Int? = 0
    get() {
        if (field != null) return field.inc()
        return null
    }

class Holder {
    val member: String? = "0"
        get() = if (field != null) field.length.toString() else null
}

fun box(): String {
    if (top != 1) return "fail top = $top"
    val member = Holder().member
    if (member != "1") return "fail member = $member"
    return "OK"
}

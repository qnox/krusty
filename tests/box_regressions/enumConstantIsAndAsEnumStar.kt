// An enum's supertype chain names kotlin.Enum, so a check or a cast of an enum constant to
// `Enum<*>` holds, and a value of another class is not one.
enum class Color { RED, GREEN }

fun box(): String {
    val constant: Any = Color.GREEN
    if (constant !is Enum<*>) return "fail is"
    val cast = constant as Enum<*>
    if (cast.name != "GREEN" || cast.ordinal != 1) return "fail cast ${cast.name} ${cast.ordinal}"
    if ((Color.RED as Any) as? Enum<*> == null) return "fail safe cast"
    val text: Any = "text"
    if (text is Enum<*>) return "fail string is"
    if ((text as? Enum<*>) != null) return "fail string safe cast"
    return "OK"
}

fun describe(value: Boolean?) = "Boolean:$value"
fun describe(value: Int?) = "Int:$value"
fun describe(value: Long?) = "Long:$value"
fun describe(value: Double?) = "Double:$value"
fun describe(value: Float?) = "Float:$value"
fun describe(value: Char?) = "Char:$value"
fun describe(value: Byte?) = "Byte:$value"
fun describe(value: Short?) = "Short:$value"

fun argumentOfWhen(value: Any?): String = when (value) {
    is Boolean -> describe(value)
    is Int -> describe(value)
    is Long -> describe(value)
    is Double -> describe(value)
    is Float -> describe(value)
    is Char -> describe(value)
    is Byte -> describe(value)
    is Short -> describe(value)
    else -> "other"
}

fun argumentOfIf(value: Any?): String = if (value is Boolean) describe(value) else "other"

fun booleanArm(value: Any?): Boolean? = when (value) {
    is Boolean -> value
    else -> null
}

fun intArm(value: Any?): Int? = when (value) {
    is Int -> value
    else -> null
}

fun longArm(value: Any?): Long? = when (value) {
    is Long -> value
    else -> null
}

fun doubleArm(value: Any?): Double? = when (value) {
    is Double -> value
    else -> null
}

fun charArm(value: Any?): Char? = when (value) {
    is Char -> value
    else -> null
}

fun ifArm(value: Any?): Boolean? = if (value is Boolean) value else null

fun returnedArm(value: Any?): Int? {
    if (value is Int) return value
    return null
}

fun convertedToChar(value: Any): Char {
    if (value is Int) return value.toChar()
    return '?'
}

fun convertedToBoxedLong(value: Any): Long? {
    if (value is Int) return value.toLong()
    return null
}

fun wideArm(x: Any): Number? = if (x is Int) x else null

fun declaredNullable(x: Any): Int? {
    val y: Int? = if (x is Int) x else null
    return y
}

fun inTry(x: Any?): Any? = try { if (x is Int) x else null } catch (e: Exception) { null }

fun assigned(x: Any?): Any? {
    var y: Any? = null
    if (x is Int) y = x
    return y
}

fun inVararg(x: Any?): List<Any?> = if (x is Int) listOf(x, x) else emptyList()

fun fromNumber(x: Number?): Int? = if (x is Int) x else null

fun box(): String {
    val described = listOf(
        argumentOfWhen(true),
        argumentOfWhen(1),
        argumentOfWhen(2L),
        argumentOfWhen(3.0),
        argumentOfWhen(4f),
        argumentOfWhen('c'),
        argumentOfWhen(5.toByte()),
        argumentOfWhen(6.toShort()),
        argumentOfWhen("s"),
        argumentOfWhen(null),
    )
    if (described != listOf("Boolean:true", "Int:1", "Long:2", "Double:3.0", "Float:4.0", "Char:c", "Byte:5", "Short:6", "other", "other")) {
        return "argument of when: $described"
    }
    if (argumentOfIf(false) != "Boolean:false" || argumentOfIf(1) != "other") return "argument of if"
    if (booleanArm(true) != true || booleanArm("x") != null) return "boolean arm"
    if (intArm(7) != 7 || intArm(null) != null) return "int arm"
    if (longArm(8L) != 8L || longArm(1) != null) return "long arm"
    if (doubleArm(1.5) != 1.5 || doubleArm(1) != null) return "double arm"
    if (charArm('q') != 'q' || charArm(1) != null) return "char arm"
    if (ifArm(false) != false || ifArm(null) != null) return "if arm"
    if (returnedArm(9) != 9 || returnedArm("x") != null) return "returned arm"
    if (convertedToChar(65) != 'A' || convertedToChar("x") != '?') return "converted to char"
    if (convertedToBoxedLong(4) != 4L || convertedToBoxedLong("x") != null) return "converted to long"
    if (wideArm(1) != 1 || wideArm("x") != null) return "wide arm"
    if (declaredNullable(2) != 2 || declaredNullable("x") != null) return "declared nullable"
    if (inTry(3) != 3 || inTry("x") != null) return "in try"
    if (assigned(4) != 4 || assigned("x") != null) return "assigned"
    if (inVararg(5) != listOf(5, 5) || inVararg("x") != emptyList<Any?>()) return "in vararg"
    if (fromNumber(6) != 6 || fromNumber(7L) != null) return "from number"
    return "OK"
}

// WITH_STDLIB

object Obj
fun unitCall() {}
fun intCall(): Int = 1
fun strCall(): String = "a"
fun nullableStrCall(flag: Boolean): String? = if (flag) "b" else null
fun uintCall(): UInt = 7u
fun nullableUintCall(flag: Boolean): UInt? = if (flag) 8u else null

fun unitCallAsAny(): Any? = unitCall() as? Any
fun unitCallAsNullableAny(): Any? = unitCall() as? Any?
fun unitSingletonAsAny(): Any? = Unit as? Any
fun intCallAsAny(): Any? = intCall() as? Any
fun strCallAsAny(): Any? = strCall() as? Any
fun nullableStrCallAsNullableAny(flag: Boolean): Any? = nullableStrCall(flag) as? Any?
fun objectAsAny(): Any? = Obj as? Any
fun literalAsAny(): Any? = "hi" as? Any

fun paramAnyNullableAsAny(x: Any?): Any? = x as? Any
fun paramAnyAsAny(x: Any): Any? = x as? Any
fun paramStringNullableAsAny(x: String?): Any? = x as? Any
fun paramUnitAsAny(x: Unit): Any? = x as? Any
fun localUnitValAsAny(): Any? {
    val x = unitCall()
    return x as? Any
}
fun paramIntAsAny(x: Int): Any? = x as? Any
fun paramIntAsInt(x: Int): Int? = x as? Int
fun paramIntAsNumber(x: Int): Number? = x as? Number
fun paramIntAsString(x: Int): String? = x as? String
fun paramIntNullableAsInt(x: Int?): Int? = x as? Int
fun paramIntNullableAsAny(x: Int?): Any? = x as? Any

fun <T> genericParamAsAny(x: T): Any? = x as? Any
fun <T> strNullableAsGeneric(x: String?): T? = x as? T
fun <T : CharSequence?> boundedParamAsCharSequence(x: T): CharSequence? = x as? CharSequence
fun <T> strCallAsGeneric(): T? = strCall() as? T

fun uintParamAsAny(u: UInt): Any? = u as? Any
fun uintParamAsUint(u: UInt): UInt? = u as? UInt
fun uintCallAsAny(): Any? = uintCall() as? Any
fun uintCallAsUint(): UInt? = uintCall() as? UInt
fun uintNullableParamAsUint(u: UInt?): UInt? = u as? UInt
fun uintNullableParamAsAny(u: UInt?): Any? = u as? Any
fun uintNullableCallAsUint(flag: Boolean): UInt? = nullableUintCall(flag) as? UInt

fun mutableNullableStrVarAsAny(flag: Boolean): Any? {
    var x: String? = nullableStrCall(flag)
    return x as? Any
}

fun mutableIntVarAsAny(): Any? {
    var x = 1
    return x as? Any
}

fun box(): String {
    if (unitCallAsAny() != Unit) return "fail 1"
    if (unitCallAsNullableAny() != Unit) return "fail 2"
    if (unitSingletonAsAny() != Unit) return "fail 3"
    if (intCallAsAny() != 1) return "fail 4"
    if (strCallAsAny() != "a") return "fail 5"
    if (nullableStrCallAsNullableAny(true) != "b" || nullableStrCallAsNullableAny(false) != null) return "fail 6"
    if (objectAsAny() !== Obj) return "fail 7"
    if (literalAsAny() != "hi") return "fail 8"

    if (paramAnyNullableAsAny("ok") != "ok" || paramAnyNullableAsAny(null) != null) return "fail 9"
    if (paramAnyAsAny(5) != 5) return "fail 10"
    if (paramStringNullableAsAny("s") != "s" || paramStringNullableAsAny(null) != null) return "fail 11"
    if (paramUnitAsAny(Unit) != Unit) return "fail 12"
    if (localUnitValAsAny() != Unit) return "fail 13"
    if (paramIntAsAny(4) != 4) return "fail 14"
    if (paramIntAsInt(5) != 5) return "fail 15"
    if (paramIntAsNumber(6) != 6) return "fail 16"
    if (paramIntAsString(7) != null) return "fail 17"
    if (paramIntNullableAsInt(8) != 8 || paramIntNullableAsInt(null) != null) return "fail 18"
    if (paramIntNullableAsAny(9) != 9 || paramIntNullableAsAny(null) != null) return "fail 19"

    if (genericParamAsAny("g") != "g" || genericParamAsAny<String?>(null) != null) return "fail 20"
    if (strNullableAsGeneric<String>("t") != "t" || strNullableAsGeneric<String>(null) != null) return "fail 21"
    if (boundedParamAsCharSequence<String>("cs") != "cs" || boundedParamAsCharSequence<String?>(null) != null) return "fail 22"
    if (strCallAsGeneric<String>() != "a") return "fail 23"

    if (uintParamAsAny(7u) != 7u) return "fail 24"
    if (uintParamAsUint(7u) != 7u) return "fail 25"
    if (uintCallAsAny() != 7u) return "fail 26"
    if (uintCallAsUint() != 7u) return "fail 27"
    if (uintNullableParamAsUint(8u) != 8u || uintNullableParamAsUint(null) != null) return "fail 28"
    if (uintNullableParamAsAny(8u) != 8u || uintNullableParamAsAny(null) != null) return "fail 29"
    if (uintNullableCallAsUint(true) != 8u || uintNullableCallAsUint(false) != null) return "fail 30"

    if (mutableNullableStrVarAsAny(true) != "b" || mutableNullableStrVarAsAny(false) != null) return "fail 31"
    if (mutableIntVarAsAny() != 1) return "fail 32"
    return "OK"
}

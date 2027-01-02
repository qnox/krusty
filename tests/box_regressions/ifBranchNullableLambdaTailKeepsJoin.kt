// WITH_STDLIB
enum class SomeEnum { ENTRY }

inline fun <reified E : Enum<E>> valueOfOrNull(value: String): E? {
    for (enumValue in enumValues<E>()) {
        if (enumValue.name == value) return enumValue
    }
    return null
}

fun pick(s: String): SomeEnum? = if (s == "none") SomeEnum.ENTRY else s.let { valueOfOrNull<SomeEnum>(it) }

fun box(): String {
    val a = if ("x" == "none") SomeEnum.ENTRY else "ENTRY".let { valueOfOrNull<SomeEnum>(it) }
    return if (a == SomeEnum.ENTRY && pick("none") == SomeEnum.ENTRY) "OK" else "fail"
}

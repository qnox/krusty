// WITH_STDLIB
class Source(val values: Map<String, String?>)

class Holder(val primary: Any?, val fallback: Map<String, String?>)

class Box(val n: Int, val s: String, val t: String?)

fun domain(holder: Holder): String {
    val value =
        when (val primary = holder.primary) {
            is Source -> primary.values["domain"]?.trim()
            else -> null
        } ?: holder.fallback["domain"]?.trim()
            ?: error("missing")
    return value
}

fun chain(first: String?, second: String?, third: String?): String =
    first?.trim() ?: second?.trim() ?: third?.trim() ?: "none"

fun plain(first: String?, second: String?): String = first ?: second?.trim() ?: "none"

fun nonNull(a: Box?, b: Box?): String = a?.s ?: b?.s ?: "none"

fun nullableThenNonNull(a: Box?, b: Box?): String = a?.t ?: b?.s ?: "none"

fun nullableBoth(a: Box?, b: Box?): String = a?.t ?: b?.t ?: "none"

fun four(a: Box?, b: Box?, c: Box?, d: Box?): String = a?.s ?: b?.s ?: c?.s ?: d?.s ?: "none"

fun scalar(a: Box?, b: Box?): Int = a?.n ?: b?.n ?: 0

fun plainBetween(a: Box?, b: Box?, x: String?): String = a?.s ?: x ?: b?.s ?: "none"

fun cast(a: Any?, b: Any?): String = (a as? String)?.trim() ?: (b as? String)?.trim() ?: "none"

fun early(a: Box?, b: Box?): String {
    val value = a?.s ?: b?.s ?: return "early"
    return value
}

fun platform(a: String?, properties: java.util.Properties?): String =
    a?.trim() ?: properties?.getProperty("missing") ?: "fallback"

fun box(): String {
    if (platform(null, java.util.Properties()) != "fallback" || platform(" a ", null) != "a") return "Fail platform"

    if (domain(Holder(Source(mapOf("domain" to " a ")), emptyMap())) != "a") return "Fail primary"
    if (domain(Holder(null, mapOf("domain" to " b "))) != "b") return "Fail fallback"
    if (domain(Holder(Source(emptyMap()), mapOf("domain" to "c"))) != "c") return "Fail missing primary"
    try {
        domain(Holder(null, emptyMap()))
        return "Fail error"
    } catch (_: IllegalStateException) {
    }
    if (chain(" x ", null, null) != "x") return "Fail chain first"
    if (chain(null, " y ", null) != "y") return "Fail chain second"
    if (chain(null, null, " z ") != "z") return "Fail chain third"
    if (chain(null, null, null) != "none") return "Fail chain none"
    if (plain("p", " q ") != "p") return "Fail plain first"
    if (plain(null, " q ") != "q") return "Fail plain second"
    if (plain(null, null) != "none") return "Fail plain none"
    val full = Box(1, "s", "t")
    val noText = Box(2, "u", null)
    if (nonNull(full, noText) != "s" || nonNull(null, noText) != "u" || nonNull(null, null) != "none") return "Fail nonNull"
    if (nullableThenNonNull(full, noText) != "t" || nullableThenNonNull(noText, full) != "s" || nullableThenNonNull(null, null) != "none") {
        return "Fail nullableThenNonNull"
    }
    if (nullableBoth(noText, full) != "t" || nullableBoth(noText, noText) != "none") return "Fail nullableBoth"
    if (four(null, null, null, noText) != "u" || four(null, null, null, null) != "none") return "Fail four"
    if (scalar(null, noText) != 2 || scalar(null, null) != 0 || scalar(full, null) != 1) return "Fail scalar"
    if (plainBetween(null, noText, null) != "u" || plainBetween(null, noText, "x") != "x") return "Fail plainBetween"
    if (cast(1, " m ") != "m" || cast(" k ", 2) != "k" || cast(1, 2) != "none") return "Fail cast"
    if (early(null, null) != "early" || early(null, noText) != "u") return "Fail early"
    return "OK"
}

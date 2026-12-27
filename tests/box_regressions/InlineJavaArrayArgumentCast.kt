// A Java method's array result, asserted not null, is cast to the erasure of what receives it: a
// declared array of a wider element type, or a generic `Array<out T>` parameter (`Object[]`).
inline fun <T> count(prefix: Int, items: Array<out T>): Int = prefix + items.size

fun <T> size(items: Array<out T>): Int = items.size

fun declaredSize(items: Array<out Any>): Int = items.size

fun parts(text: java.lang.String): Int {
    var total = 0
    text.split(",").forEach { total += it.length }
    return total
}

fun widened(text: java.lang.String): Array<out CharSequence> = text.split(",")

fun box(): String {
    @Suppress("PLATFORM_CLASS_MAPPED_TO_KOTLIN")
    val text = java.lang.String("a,bb,ccc")
    if (parts(text) != 6) return "forEach"
    if (count(1, text.split(",")) != 4) return "inline argument"
    if (size(text.split(",")) != 3) return "generic argument"
    if (declaredSize(text.split(",")) != 3) return "declared argument"
    val local: Array<out CharSequence> = text.split(",")
    if (local.size != 3) return "local"
    if (widened(text).size != 3) return "returned"
    return "OK"
}

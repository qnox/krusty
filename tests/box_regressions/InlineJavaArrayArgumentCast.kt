// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: checks the CHECKCAST the JVM writes over a Java method's array result.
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

// A smart cast from one array type to another writes no cast before `arraylength`.
fun reassigned(text: java.lang.String): Int {
    var items: Array<out Any> = text.split(",")
    items = text.split("b")
    return items.size
}

fun assignedLater(text: java.lang.String): Int {
    val items: Array<out Any>
    items = text.split(",")
    return items.size
}

fun replaced(text: java.lang.String): Any {
    var items: Array<out Any> = arrayOf(1)
    items = text.split(",")
    return items[0]
}

// An inline function takes the variable at its declared type: no cast of the array, and each
// element is cast as it is read.
fun iterated(text: java.lang.String): Int {
    var items: Array<out Any> = arrayOf(1)
    items = text.split(",")
    var total = 0
    items.forEach { total += 1 }
    return total
}

fun iteratedKotlin(source: Array<String>): Int {
    var items: Array<out Any> = arrayOf(1)
    items = source
    var total = 0
    items.forEach { total += 1 }
    return total
}

fun writtenCast(items: Array<out Any>): Int {
    @Suppress("UNCHECKED_CAST")
    items as Array<String>
    return items.size + items[0].length
}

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
    if (reassigned(text) != 3) return "reassigned"
    if (assignedLater(text) != 3) return "assigned later"
    if (replaced(text) != "a") return "replaced"
    if (iterated(text) != 3) return "iterated"
    if (iteratedKotlin(arrayOf("a", "b")) != 2) return "iterated Kotlin"
    if (writtenCast(arrayOf("ab", "c")) != 4) return "written cast"
    return "OK"
}

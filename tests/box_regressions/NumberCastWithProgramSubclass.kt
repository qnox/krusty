// WITH_STDLIB
// A program class that extends `Number` must not take the builtin boxes out of `is Number` and
// `as Number`: an `Int` or a `Long` read as `Any?` is still a `Number`.
class Seven : Number() {
    override fun toByte(): Byte = 7
    override fun toShort(): Short = 7
    override fun toInt(): Int = 7
    override fun toLong(): Long = 7
    override fun toFloat(): Float = 7f
    override fun toDouble(): Double = 7.0
}

fun cast(value: Any?) = (value as Number).toInt()

fun failure(read: () -> Any): String =
    try { "${read()}" } catch (e: NullPointerException) { "NPE" } catch (e: ClassCastException) { "CCE" }

fun box(): String {
    val casts = "${failure { cast(3) }} ${failure { cast(4L) }} ${failure { cast(Seven()) }}"
    if (casts != "3 4 7") return "fail casts: $casts"

    val values: List<Any?> = listOf(1.toByte(), 2.toShort(), 3, 4L, 5.5f, 6.5, Seven())
    val expectedInt = listOf(1, 2, 3, 4, 5, 6, 7)
    if (values.map { (it as Number).toInt() } != expectedInt) return "toInt"
    if (values.map { (it as Number).toLong() } != expectedInt.map { it.toLong() }) return "toLong"
    if (values.map { (it as Number).toByte() } != expectedInt.map { it.toByte() }) return "toByte"
    if (values.map { (it as Number).toShort() } != expectedInt.map { it.toShort() }) return "toShort"
    if (values.map { (it as Number).toDouble() } != listOf(1.0, 2.0, 3.0, 4.0, 5.5, 6.5, 7.0)) return "toDouble"
    if (values.map { (it as Number).toFloat() } != listOf(1f, 2f, 3f, 4f, 5.5f, 6.5f, 7f)) return "toFloat"
    if (values.any { it !is Number }) return "is Number"
    if (values.map { (it as? Number)?.toInt() } != expectedInt) return "as? Number"
    val texts: List<Any?> = listOf("x")
    if (texts.any { (it as? Number) != null || it is Number }) return "String is no Number"
    if (failure { cast("x") } != "CCE") return "cast String"
    return "OK"
}

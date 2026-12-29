// WITH_STDLIB
// OPTIONAL_JVM_INLINE_ANNOTATION

// `==` on a value cast to a value class compares the carried values: the box the cast yields is
// opened first, on whichever side of the comparison it stands.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Count(val value: Long)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Label(val text: String)

fun castOnTheLeft(boxed: Any, value: Count): Boolean = boxed as Count == value
fun castOnTheRight(boxed: Any, value: Count): Boolean = value == boxed as Count
fun castOnBothSides(left: Any, right: Any): Boolean = left as Count == right as Count
fun castDiffers(boxed: Any, value: Count): Boolean = boxed as Count != value
fun castAgainstNullable(boxed: Any, value: Count?): Boolean = boxed as Count == value
fun castAgainstAny(boxed: Any, value: Any?): Boolean = boxed as Count == value
fun nonNullCast(boxed: Any?, value: Count): Boolean = boxed!! as Count == value
fun condition(boxed: Any, value: Count): Int = if (boxed as Count == value) 1 else 2
fun textOnTheLeft(boxed: Any, value: Label): Boolean = boxed as Label == value
fun textAgainstNullable(boxed: Any, value: Label?): Boolean = value == boxed as Label

fun localBox(value: Count): Boolean {
    val boxed: Any = Count(3)
    return boxed as Count == value
}

fun smartCast(boxed: Any, value: Count): Boolean {
    if (boxed is Count) return boxed as Count == value
    return false
}

fun box(): String {
    val three = Count(3)
    val four = Count(4)
    if (!castOnTheLeft(three, three) || castOnTheLeft(four, three)) return "left"
    if (!castOnTheRight(three, three) || castOnTheRight(four, three)) return "right"
    if (!castOnBothSides(three, three) || castOnBothSides(three, four)) return "both"
    if (castDiffers(three, three) || !castDiffers(four, three)) return "differs"
    if (!castAgainstNullable(three, three) || castAgainstNullable(three, null)) return "nullable"
    if (!castAgainstAny(three, three) || castAgainstAny(three, 3L)) return "any"
    if (!nonNullCast(three, three) || nonNullCast(four, three)) return "non-null"
    if (condition(three, three) != 1 || condition(four, three) != 2) return "condition"
    if (!textOnTheLeft(Label("a"), Label("a")) || textOnTheLeft(Label("a"), Label("b"))) return "text"
    if (!textAgainstNullable(Label("a"), Label("a")) || textAgainstNullable(Label("a"), null)) return "nullable text"
    if (!localBox(three) || localBox(four)) return "local"
    if (!smartCast(three, three) || smartCast(3L, three)) return "smart cast"
    return "OK"
}

// WITH_STDLIB

OPTIONAL_JVM_INLINE_ANNOTATION
value class Name(val text: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Holder(val name: Name?)

data class Labelled(val name: Name?, val weight: Int)

fun box(): String {
    val names = listOf(Name("a"), Name("b"), null)
    for (left in names) {
        for (right in names) {
            val same = left?.text == right?.text
            if ((Holder(left) == Holder(right)) != same) return "fail value class $left $right"
            if ((Labelled(left, 1) == Labelled(right, 1)) != same) return "fail data class $left $right"
        }
    }
    return "OK"
}

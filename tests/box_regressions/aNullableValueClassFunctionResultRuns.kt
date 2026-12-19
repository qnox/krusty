OPTIONAL_JVM_INLINE_ANNOTATION value class Tag(val name: String)
fun apply(f: (Tag?) -> Tag?, t: Tag?): Tag? = f(t)
fun same(t: Tag?): Tag? = t
fun none(t: Tag?): Tag? = null
fun box(): String {
    if (apply(::same, Tag("O"))?.name != "O") return "same"
    if (apply(::none, Tag("x")) != null) return "none"
    if (apply(::same, null) != null) return "null argument"
    return "OK"
}

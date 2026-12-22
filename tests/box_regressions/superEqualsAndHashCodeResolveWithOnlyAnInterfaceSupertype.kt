interface Marker
class Plain(val tag: String) : Marker {
    override fun equals(other: Any?): Boolean {
        if (super.equals(other)) return true
        return other is Plain && other.tag == tag
    }
    override fun hashCode(): Int = super.hashCode() + tag.length
}
fun box(): String {
    val a = Plain("x")
    if (!a.equals(a)) return "fail: identity"
    if (!a.equals(Plain("x"))) return "fail: equal tags"
    if (a.equals(Plain("y"))) return "fail: different tags"
    return "OK"
}

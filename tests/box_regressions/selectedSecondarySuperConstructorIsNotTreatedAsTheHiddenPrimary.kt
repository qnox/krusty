OPTIONAL_JVM_INLINE_ANNOTATION value class Tag(val raw: Int)
open class Base(val tag: Tag) {
    constructor(value: Int, positive: Boolean) :
        this(Tag(if (positive) value else -value))
}
class PrimaryChild : Base(3, true)
class SecondaryChild : Base {
    constructor() : super(4, true)
}
fun box(): String {
    if (PrimaryChild().tag.raw != 3) return "FAIL primary child"
    if (SecondaryChild().tag.raw != 4) return "FAIL secondary child"
    return "OK"
}

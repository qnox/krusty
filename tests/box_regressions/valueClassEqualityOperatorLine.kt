// WITH_STDLIB
OPTIONAL_JVM_INLINE_ANNOTATION
value class OpId(val value: String) {
    companion object {
        operator fun invoke(): OpId = OpId("n")
    }
}

class Holder(val id: OpId) {
    fun same(): Boolean =
        id ==
            OpId()

    fun differs(other: OpId): Boolean =
        id !=
            other

    fun differsFromDefault(): Boolean =
        id !=
            OpId()

    fun inCondition(): Boolean =
        if (id !=
            OpId()) true else false
}

fun box(): String {
    val h = Holder(OpId("n"))
    if (!h.same()) return "Fail same"
    if (h.differs(OpId("n"))) return "Fail differs"
    if (!h.differs(OpId("m"))) return "Fail differs other"
    if (h.differsFromDefault()) return "Fail default"
    if (h.inCondition()) return "Fail condition"
    if (!Holder(OpId("x")).inCondition()) return "Fail condition other"
    return "OK"
}

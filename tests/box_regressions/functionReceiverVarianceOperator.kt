@file:Suppress("OPTIONAL_DECLARATION_USAGE_IN_NON_COMMON_SOURCE")
// WITH_STDLIB

class Session(val tag: String)

open class BaseA(val session: Session) {
    open fun describe(): String = "BaseA(${session.tag})"
}

class SubA(session: Session) : BaseA(session) {
    override fun describe(): String = "SubA(${session.tag})"
}

open class BaseB(val label: String)

class SubB(label: String) : BaseB(label)

fun makeSubB(session: Session): SubB = SubB("SubB(${session.tag})")

fun acceptBaseA(base: BaseA): String = "accepted:${base.describe()}"

class Registrar {
    val log = mutableListOf<String>()

    operator fun ((Session) -> BaseA).unaryPlus() {
        log.add("A:" + this(Session("s1")).describe())
    }

    @kotlin.jvm.JvmName("plusB")
    operator fun ((Session) -> BaseB).unaryPlus() {
        log.add("B:" + this(Session("s2")).label)
    }

    fun registerAll() {
        +::SubA
        +::makeSubB
        val fn: (Session) -> SubA = ::SubA
        +fn
    }
}

fun ((SubA) -> String).runWithSub(s: SubA): String = this(s)

fun <R> ((Session) -> R).invokeWith(s: Session): R = this(s)

fun box(): String {
    val registrar = Registrar()
    registrar.registerAll()
    val recorded = registrar.log.joinToString("|")
    if (recorded != "A:SubA(s1)|B:SubB(s2)|A:SubA(s1)") {
        return "FAIL registrar: $recorded"
    }

    val fromRef = (::acceptBaseA).runWithSub(SubA(Session("s3")))
    if (fromRef != "accepted:SubA(s3)") {
        return "FAIL contravariant ref: $fromRef"
    }

    val fnValue: (BaseA) -> String = ::acceptBaseA
    val fromVal = fnValue.runWithSub(SubA(Session("s4")))
    if (fromVal != "accepted:SubA(s4)") {
        return "FAIL contravariant val: $fromVal"
    }

    val created = (::SubA).invokeWith(Session("s5"))
    if (created.describe() != "SubA(s5)") {
        return "FAIL generic ref: ${created.describe()}"
    }

    return "OK"
}

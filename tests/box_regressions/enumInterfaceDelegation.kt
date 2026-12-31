interface H {
    fun h(): String
    val p: String
}

class Im(private val s: String) : H {
    override fun h() = s
    override val p: String
        get() = s + "p"
}

val log = StringBuilder()

fun delegate(s: String): H {
    log.append("<", s, ">")
    return Im(s)
}

enum class WithEntryBody : H by delegate("a") {
    E1 {
        override fun x() = "1"
    },
    E2;

    open fun x() = "2"
}

enum class Plain : H by delegate("b") { E1, E2 }

enum class FromParameter(h: H) : H by h { E1(Im("c")), E2(Im("d")) }

enum class FromProperty(val inner: H) : H by inner {
    E1(Im("e")) {
        override fun h() = "own" + inner.h()
    },
    E2(Im("f"))
}

interface G {
    fun z(): String
}

class Gi(private val s: String) : G {
    override fun z() = s
}

// Two delegations, one of them to a constructor property: the delegate field of the other precedes
// the property's own field.
enum class Two(val a: H, b: G) : H by a, G by b {
    E1(Im("q"), Gi("r"))
}

fun read(h: H) = h.h() + h.p

fun box(): String {
    val body = read(WithEntryBody.E1) + read(WithEntryBody.E2) + WithEntryBody.E1.x() + WithEntryBody.E2.x()
    if (body != "aapaap12") return "body: $body"
    val plain = read(Plain.E1) + read(Plain.E2)
    if (plain != "bbpbbp") return "plain: $plain"
    val parameter = read(FromParameter.E1) + read(FromParameter.E2)
    if (parameter != "ccpddp") return "parameter: $parameter"
    val property = read(FromProperty.E1) + read(FromProperty.E2)
    if (property != "owneepffp") return "property: $property"
    val two = read(Two.E1) + Two.E1.z() + Two.E1.a.h()
    if (two != "qqprq") return "two: $two"
    return if (log.toString() == "<a><a><b><b>") "OK" else "log: $log"
}

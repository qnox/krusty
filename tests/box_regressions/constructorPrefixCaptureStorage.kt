interface PrefixCallback {
    fun call(): String
}

interface PrefixOther {
    fun value(): String
}

open class StringHolder(val s: String)
open class FnHolder(val fn: () -> String)
open class CallbackHolder(val cb: PrefixCallback)
open class BoxedOther(val inner: PrefixOther)

fun testLocalHierarchy(superOnly: String, alsoBody: String): String {
    open class Base {
        open fun read(): String = superOnly + alsoBody
    }
    class Derived : Base() {
        fun extra(): String = alsoBody
    }
    return Derived().read() + Derived().extra()
}

fun testAnonymousExtendingLocal(a: String, b: String): String {
    open class Base {
        open fun read(): String = a + b
    }
    val anon = object : Base() {}
    return anon.read()
}

fun testForwardedAnonymousInSuper(msg: String): String {
    class Local : CallbackHolder(
        object : BoxedOther(object : PrefixOther { override fun value(): String = msg }), PrefixCallback {
            override fun call(): String = inner.value()
        }
    )
    return Local().cb.call()
}

fun testLocalFunctionInSuper(x: String): String {
    fun helper(): String = x
    class Direct : StringHolder(helper())
    class ViaLambda : FnHolder({ helper() })
    class AlsoInBody : StringHolder(helper()) {
        fun fromBody(): String = helper()
    }
    return Direct().s + ViaLambda().fn() + AlsoInBody().s + AlsoInBody().fromBody()
}

fun testLocalClassifierInSuper(x: String): String {
    class Helper {
        fun get(): String = x
    }
    class PrefixOnly : StringHolder(Helper().get())
    class PrefixAndBody : StringHolder(Helper().get()) {
        fun again(): String = Helper().get()
    }
    return PrefixOnly().s + PrefixAndBody().s + PrefixAndBody().again()
}

fun testSecondaryDelegation(a: String, b: String): String {
    fun helper(): String = b
    class SubWithThis(tag: String) : StringHolder(tag) {
        constructor() : this(a)
    }
    class SubWithLocalFun : StringHolder {
        constructor() : super(helper())
    }
    return SubWithThis().s + SubWithLocalFun().s
}

fun box(): String {
    val r1 = testLocalHierarchy("A", "B")
    if (r1 != "ABB") return "fail1:$r1"
    val r2 = testAnonymousExtendingLocal("C", "D")
    if (r2 != "CD") return "fail2:$r2"
    val r3 = testForwardedAnonymousInSuper("E")
    if (r3 != "E") return "fail3:$r3"
    val r4 = testLocalFunctionInSuper("F")
    if (r4 != "FFFF") return "fail4:$r4"
    val r5 = testLocalClassifierInSuper("G")
    if (r5 != "GGG") return "fail5:$r5"
    val r6 = testSecondaryDelegation("H", "I")
    if (r6 != "HI") return "fail6:$r6"
    return "OK"
}

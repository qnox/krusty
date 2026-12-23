// Delegated member-extension functions and properties dispatch through the concrete delegate's
// own overriding implementation, including value-class receivers on non-generic interfaces and
// specialized generic interfaces with overloaded extension receivers.
OPTIONAL_JVM_INLINE_ANNOTATION
value class Wrapper(val raw: String)

class Box(val raw: String)

interface ValueExt {
    fun Wrapper.describe(suffix: String): String
    val Wrapper.extVal: String
    var Wrapper.extVar: String
}

class ValueImpl : ValueExt {
    var stored: String = "init"

    override fun Wrapper.describe(suffix: String): String = "vfn:$raw:$suffix"
    override val Wrapper.extVal: String
        get() = "vval:$raw"
    override var Wrapper.extVar: String
        get() = "vvar:$raw:$stored"
        set(value) {
            stored = "$raw=$value"
        }
}

class ValueDelegating(private val delegate: ValueImpl) : ValueExt by delegate

interface GenericExt<T> {
    fun T.describe(suffix: String): String
    fun String.describeOther(suffix: Int): String
    val T.extVal: String
    var T.extVar: String
}

class GenericImpl : GenericExt<Box> {
    var stored: String = "init"

    override fun Box.describe(suffix: String): String = "gfn:$raw:$suffix"
    override fun String.describeOther(suffix: Int): String = "overload:$this:$suffix"
    override val Box.extVal: String
        get() = "gval:$raw"
    override var Box.extVar: String
        get() = "gvar:$raw:$stored"
        set(value) {
            stored = "$raw=$value"
        }
}

class GenericDelegating(private val delegate: GenericImpl) : GenericExt<Box> by delegate

fun exerciseGeneric(gd: GenericExt<Box>, b: Box): String = with(gd) {
    val f1 = b.describe("!")
    val f2 = "s".describeOther(7)
    val v1 = b.extVal
    b.extVar = "next"
    val v2 = b.extVar
    "$f1|$f2|$v1|$v2"
}

fun box(): String {
    val vd = ValueDelegating(ValueImpl())
    val gd = GenericDelegating(GenericImpl())
    val w = Wrapper("ok")
    val b = Box("ok")
    val vr = with(vd) {
        val f = w.describe("!")
        val v1 = w.extVal
        w.extVar = "next"
        val v2 = w.extVar
        "$f|$v1|$v2"
    }
    val directFn = with(gd) { b.describe("?") }
    val gr = exerciseGeneric(gd, b)
    val result = "$vr||$directFn||$gr"
    val expected = "vfn:ok:!|vval:ok|vvar:ok:ok=next||gfn:ok:?||gfn:ok:!|overload:s:7|gval:ok|gvar:ok:ok=next"
    return if (result == expected) "OK" else "FAIL: $result"
}

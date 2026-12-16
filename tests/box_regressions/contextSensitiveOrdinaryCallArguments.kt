// LANGUAGE: +ContextSensitiveResolutionUsingExpectedType

enum class CsColor { RED, BLUE }

sealed class CsShape {
    object Circle : CsShape()
    companion object {
        val DEFAULT: CsShape get() = Circle
    }
}

interface Parser<T> {
    fun parse(): T
}

object OkParser : Parser<String> {
    override fun parse(): String = "parsed"
}

fun <T> parseWith(parser: Parser<T>): T = parser.parse()
fun useParser(parser: Parser<String>): String = parser.parse()

fun <T> idValue(value: T): T = value
fun takeStrings(vararg values: String): String = values.joinToString("|")
fun copyText(from: String, prefix: String): String = "$prefix:$from"

class BoxHost(val tag: String) {
    val hostProp: String = "hp"

    fun render(extra: String): String = "$tag:$extra"

    fun runWithApply(): String {
        val sb = mutableListOf<String>()
        "applied".apply {
            sb.add(idValue(this))
            sb.add(copyText(this, this@BoxHost.tag))
        }
        return sb.joinToString(",")
    }

    fun varargConsts(): String {
        val list = mutableListOf("-scheme", CONST_NAME, COMPANION_VAL)
        return list.joinToString(",") + ";" + takeStrings(CONST_NAME, COMPANION_VAL, hostProp)
    }

    companion object {
        const val CONST_NAME = "SchemeA"
        val COMPANION_VAL = "CompB"
    }
}

fun BoxHost.extUsingThis(): String = render(idValue(this).tag)

class FieldHolder(initial: String) {
    var stored: String = initial
        get() = idValue(field)
}

class ImplicitScope(val memberVal: String)
val ImplicitScope.extVal: String get() = "ext:$memberVal"

fun ImplicitScope.readProps(): String = takeStrings(memberVal, extVal)

fun takeColor(color: CsColor): String = color.name
fun <T : CsColor> boundColor(color: T): T = color
fun takeVarargColors(vararg colors: CsColor): String = colors.joinToString(",") { it.name }
fun takeShape(shape: CsShape): String = if (shape === CsShape.Circle) "circle" else "other"

class ColorHolder {
    fun take(color: CsColor): String = color.name
}

fun acceptPair(a: String, b: String): String = "$a:$b"

fun acceptOverloaded(a: String, b: String): String = "$a:$b"
fun acceptOverloaded(a: Int, b: Int): String = "$a:$b"

fun acceptWithLambda(a: String, b: String, f: (String) -> String): String = f("$a:$b")

fun <T> acceptGeneric(a: T, b: T): String = "$a:$b"

fun acceptByteAndColor(b: Byte, c: CsColor): String = "$b:${c.name}"

class NullableHolder(val s: String?) {
    fun memberAccept(a: String, b: String): String = "$a:$b"

    fun checkTopLevel(): String = acceptPair(s!!, s)
    fun checkOverloaded(): String = acceptOverloaded(s!!, s)
    fun checkWithLambda(): String = acceptWithLambda(s!!, s) { it }
    fun checkGeneric(): String = acceptGeneric(s!!, s)
    fun checkBareMember(): String = memberAccept(s!!, s)
    fun checkQualifiedMember(): String = this.memberAccept(s!!, s)
}

fun box(): String {
    val host = BoxHost("H")
    if (host.extUsingThis() != "H:H") return "ext this: ${host.extUsingThis()}"
    if (host.runWithApply() != "applied,H:applied") return "apply this: ${host.runWithApply()}"
    if (host.varargConsts() != "-scheme,SchemeA,CompB;SchemeA|CompB|hp") return "consts: ${host.varargConsts()}"
    if (parseWith(OkParser) != "parsed") return "generic object: ${parseWith(OkParser)}"
    if (useParser(OkParser) != "parsed") return "object: ${useParser(OkParser)}"
    val fh = FieldHolder("fld")
    if (fh.stored != "fld") return "field: ${fh.stored}"
    val scopeVal = ImplicitScope("mv").readProps()
    if (scopeVal != "mv|ext:mv") return "implicit props: $scopeVal"

    if (takeColor(RED) != "RED") return "top color"
    if (boundColor<CsColor>(RED) != CsColor.RED) return "bound color"
    if (takeVarargColors(RED, BLUE) != "RED,BLUE") return "vararg color"
    if (takeShape(Circle) != "circle") return "sealed object"
    if (takeShape(DEFAULT) != "circle") return "companion prop"
    if (acceptGeneric(CsColor.RED, BLUE) != "RED:BLUE") return "generic color"
    if (acceptByteAndColor(1, RED) != "1:RED") return "byte and color"

    val nh = NullableHolder("ok")
    if (nh.checkTopLevel() != "ok:ok") return "top flow"
    if (nh.checkOverloaded() != "ok:ok") return "overloaded flow"
    if (nh.checkWithLambda() != "ok:ok") return "lambda flow"
    if (nh.checkGeneric() != "ok:ok") return "generic flow"
    if (nh.checkBareMember() != "ok:ok") return "bare member flow"
    if (nh.checkQualifiedMember() != "ok:ok") return "qualified member flow"

    val ch: ColorHolder? = ColorHolder()
    if (ColorHolder().take(BLUE) != "BLUE") return "member color"
    if (ch?.take(RED) != "RED") return "safe member color"
    val fn: (CsColor) -> String = { it.name }
    if (fn(RED) != "RED") return "invoke color"

    return "OK"
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class S(val s: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class SN(val s: String?)

OPTIONAL_JVM_INLINE_ANNOTATION
value class I(val i: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class BoxAny(val v: Any?)

fun smartS(a: Any): String = if (a is S) "v=$a" else ""
fun smartSN(a: Any?): String = if (a is SN) "v=$a" else ""
fun smartI(a: Any): String = if (a is I) "v=$a" else ""
fun smartSNull(a: Any?): String = if (a is S?) "v=$a" else ""
fun smartBoxAny(a: Any?): String = if (a is BoxAny) "v=$a" else ""

fun castS(a: Any): String = "v=${a as S}"
fun castSNull(a: Any?): String = "v=${a as S?}"
fun castI(a: Any): String = "v=${a as I}"
fun castINull(a: Any?): String = "v=${a as I?}"

fun safeCastS(a: Any?): String = "v=${a as? S}"
fun safeCastI(a: Any?): String = "v=${a as? I}"

fun invokeS(f: () -> S): String = "v=${f()}"
fun invokeSNull(f: () -> S?): String = "v=${f()}"
fun invokeI(f: () -> I): String = "v=${f()}"
fun invokeResult(f: () -> Result<Int>): String = "v=${f()}"

fun box(): String {
    if (smartS(S("a")) != "v=S(s=a)" || smartS("x") != "") return "fail smartS"
    if (smartSN(SN("b")) != "v=SN(s=b)" || smartSN(SN(null)) != "v=SN(s=null)" || smartSN(null) != "") {
        return "fail smartSN"
    }
    if (smartI(I(1)) != "v=I(i=1)" || smartI(1) != "") return "fail smartI"
    if (smartSNull(S("c")) != "v=S(s=c)" || smartSNull(null) != "v=null" || smartSNull(1) != "") {
        return "fail smartSNull"
    }
    if (smartBoxAny(BoxAny(7)) != "v=BoxAny(v=7)" || smartBoxAny(BoxAny(null)) != "v=BoxAny(v=null)" || smartBoxAny("x") != "") {
        return "fail smartBoxAny"
    }
    if (castS(S("a")) != "v=S(s=a)") return "fail castS"
    if (castSNull(S("a")) != "v=S(s=a)" || castSNull(null) != "v=null") return "fail castSNull"
    if (castI(I(2)) != "v=I(i=2)") return "fail castI"
    if (castINull(I(3)) != "v=I(i=3)" || castINull(null) != "v=null") return "fail castINull"
    if (safeCastS(S("d")) != "v=S(s=d)" || safeCastS(null) != "v=null" || safeCastS(1) != "v=null") {
        return "fail safeCastS"
    }
    if (safeCastI(I(4)) != "v=I(i=4)" || safeCastI(null) != "v=null" || safeCastI(1) != "v=null") {
        return "fail safeCastI"
    }
    if (invokeS { S("e") } != "v=S(s=e)") return "fail invokeS"
    if (invokeSNull { S("f") } != "v=S(s=f)" || invokeSNull { null } != "v=null") return "fail invokeSNull"
    if (invokeI { I(5) } != "v=I(i=5)") return "fail invokeI"
    if (invokeResult { Result.success(9) } != "v=Success(9)") return "fail invokeResult"
    return "OK"
}

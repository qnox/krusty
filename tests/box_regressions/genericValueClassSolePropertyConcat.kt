OPTIONAL_JVM_INLINE_ANNOTATION
value class S(val s: String)

OPTIONAL_JVM_INLINE_ANNOTATION
value class I(val i: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class X<T : Any>(val x: T)

OPTIONAL_JVM_INLINE_ANNOTATION
value class XN<T>(val x: T)

OPTIONAL_JVM_INLINE_ANNOTATION
value class XS<T : CharSequence>(val x: T)

OPTIONAL_JVM_INLINE_ANNOTATION
value class XStr<T : String>(val x: T)

OPTIONAL_JVM_INLINE_ANNOTATION
value class XInt<T : Int>(val x: T)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Outer(val inner: S)

fun vcInt(v: X<Int>): String = "${v.x}!"
fun vcStr(v: X<String>): String = "${v.x}!"
fun vcCS(v: X<CharSequence>): String = "${v.x}!"
fun vcNStr(v: XN<String>): String = "${v.x}!"
fun vcSVal(v: XS<String>): String = "${v.x}!"
fun vcStrBound(v: XStr<String>): String = "${v.x}!"
fun vcIntBound(v: XInt<Int>): String = "${v.x}!"
fun nestedS(v: XN<S>): String = "${v.x}!"
fun nestedSNull(v: XN<S?>): String = "${v.x}!"
fun nestedI(v: XN<I>): String = "${v.x}!"
fun nestedIntNull(v: XN<Int?>): String = "${v.x}!"
fun nestedStrNull(v: XN<String?>): String = "${v.x}!"
fun fOuter(o: Outer): String = "${o.inner}!"

fun singleStr(v: X<String>): String = "${v.x}"
fun singleInt(v: X<Int>): String = "${v.x}"
fun singleS(v: X<S>): String = "${v.x}"
fun singleStrNull(v: XN<String?>): String = "${v.x}"

fun vcToStr(v: X<String>): String = v.x.toString() + "!"
fun vcIntToStr(v: X<Int>): String = v.x.toString() + "!"
fun vcCSToStr(v: XS<String>): String = v.x.toString() + "!"
fun nestedSPlus(v: XN<S>): String = v.x.toString() + "!"

fun box(): String {
    if (vcInt(X(1)) != "1!") return "fail vcInt"
    if (vcStr(X("a")) != "a!") return "fail vcStr"
    if (vcCS(X("b")) != "b!") return "fail vcCS"
    if (vcNStr(XN("c")) != "c!") return "fail vcNStr"
    if (vcSVal(XS("d")) != "d!") return "fail vcSVal"
    if (vcStrBound(XStr("e")) != "e!") return "fail vcStrBound"
    if (vcIntBound(XInt(2)) != "2!") return "fail vcIntBound"
    if (nestedS(XN(S("f"))) != "S(s=f)!") return "fail nestedS"
    if (nestedSNull(XN(null)) != "null!") return "fail nestedSNull"
    if (nestedI(XN(I(3))) != "I(i=3)!") return "fail nestedI"
    if (nestedIntNull(XN(null)) != "null!") return "fail nestedIntNull"
    if (nestedStrNull(XN(null)) != "null!") return "fail nestedStrNull"
    if (fOuter(Outer(S("g"))) != "S(s=g)!") return "fail fOuter"
    if (singleStr(X("h")) != "h") return "fail singleStr"
    if (singleInt(X(4)) != "4") return "fail singleInt"
    if (singleS(X(S("i"))) != "S(s=i)") return "fail singleS"
    if (singleStrNull(XN(null)) != "null") return "fail singleStrNull"
    if (vcToStr(X("j")) != "j!") return "fail vcToStr"
    if (vcIntToStr(X(5)) != "5!") return "fail vcIntToStr"
    if (vcCSToStr(XS("k")) != "k!") return "fail vcCSToStr"
    if (nestedSPlus(XN(S("l"))) != "S(s=l)!") return "fail nestedSPlus"
    return "OK"
}

OPTIONAL_JVM_INLINE_ANNOTATION value class X(val x: Any)
OPTIONAL_JVM_INLINE_ANNOTATION value class S(val s: String)
OPTIONAL_JVM_INLINE_ANNOTATION value class Y(val y: Any?)
OPTIONAL_JVM_INLINE_ANNOTATION value class P(val p: Int)

fun getX(): X? = null
fun singleX(x: X?): String = "$x"
fun multiX(a: X?, b: X): String = "$a-$b"
fun callSingle(): String = "${getX()}"
fun callMulti(): String = "${getX()}-ok"
fun whenXNull(flag: Boolean): String = "${if (flag) X("a") else null}"
fun whenXNonNull(flag: Boolean): String = "${if (flag) X("a") else X("b")}"
fun singleS(s: S?): String = "$s"
fun multiS(a: S?, b: S): String = "$a-$b"
fun singleY(y: Y?): String = "$y"
fun multiY(a: Y?, b: Y): String = "$a-$b"
fun whenY(flag: Boolean): String = "${if (flag) Y(null) else Y("a")}"
fun whenYMulti(flag: Boolean): String = "v=${if (flag) Y(null) else Y("a")}"
fun whenP(flag: Boolean): String = "${if (flag) P(1) else P(2)}"

fun box(): String {
    if (singleX(null) != "null") return "F1"
    if (singleX(X("ok")) != "X(x=ok)") return "F2"
    if (multiX(null, X(1)) != "null-X(x=1)") return "F3"
    if (callSingle() != "null" || callMulti() != "null-ok") return "F4"
    if (whenXNull(true) != "X(x=a)" || whenXNull(false) != "null") return "F5"
    if (whenXNonNull(true) != "X(x=a)" || whenXNonNull(false) != "X(x=b)") return "F6"
    if (singleS(null) != "null" || multiS(S("a"), S("b")) != "S(s=a)-S(s=b)") return "F7"
    if (singleY(null) != "null" || singleY(Y(null)) != "Y(y=null)") return "F8"
    if (multiY(null, Y(1)) != "null-Y(y=1)") return "F9"
    if (whenY(true) != "Y(y=null)" || whenYMulti(false) != "v=Y(y=a)") return "F10"
    if (whenP(true) != "P(p=1)" || whenP(false) != "P(p=2)") return "F11"
    return "OK"
}

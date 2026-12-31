// A delegated local declared in a primary constructor's default argument is read through its getter.
class Holder(val d: Int = run { val t by lazy { 3 }; t })

fun box(): String {
    val d = Holder().d
    return if (d == 3) "OK" else "fail: $d"
}

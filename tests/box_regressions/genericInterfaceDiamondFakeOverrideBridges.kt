interface IG<T> {
    fun bar(x: T): T
}

interface IG2<T> {
    fun bar(x: T): T
}

open class BG {
    open fun bar(x: CharSequence): String = x.toString()
}

open class CG : BG(), IG<CharSequence>

class DG2 : CG(), IG2<CharSequence>

interface IP<T> {
    var gp: T
}

interface IP2<T> {
    var gp: T
}

open class BP {
    open var gp: String = "gp"
}

open class CP : BP(), IP<String>

class DP2 : CP(), IP2<String>

fun box(): String {
    val dg2: IG2<CharSequence> = DG2()
    val dp2: IP2<String> = DP2()
    dp2.gp = "gp3"
    return if (dg2.bar("bar2") == "bar2" && dp2.gp == "gp3") "OK" else "FAIL"
}

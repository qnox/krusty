// KOTLINC_VERSION: [2.5.0,)
// kotlinc 2.4 crashes lowering a reference that binds more than one value
// (JvmContextualReferenceBindingSeveralValuesCrashes), so the program has no 2.4 oracle.
// LANGUAGE: +ContextParameters +CallableReferencesToContextual
class Cls {
    context(c: String)
    fun member(): String = "$c-member"
}

context(c: String)
fun String.ext(): String = "$c-ext-$this"

context(c: String)
fun single(): String = "$c-single"

context(a: String, b: Int)
fun twoCtx(): String = "$a-$b"

fun box(): String {
    context("ctx", 1) {
        val two: () -> String = ::twoCtx
        if (two() != "ctx-1") return "FAIL two"

        val eBound: () -> String = "R"::ext
        if (eBound() != "ctx-ext-R") return "FAIL eBound"

        val eUnbound: (String) -> String = String::ext
        if (eUnbound("R") != "ctx-ext-R") return "FAIL eUnbound"

        val mBound: () -> String = Cls()::member
        if (mBound() != "ctx-member") return "FAIL mBound"

        val mUnbound: (Cls) -> String = Cls::member
        if (mUnbound(Cls()) != "ctx-member") return "FAIL mUnbound"

        val s: () -> String = ::single
        if (s() != "ctx-single") return "FAIL s"
    }
    return "OK"
}

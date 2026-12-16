// WITH_STDLIB

inline fun <T> passInline(x: T): T = x

class DelegateBox(var value: String) {
    operator fun getValue(thisRef: Any?, p: Any?) = value
    operator fun setValue(thisRef: Any?, p: Any?, newValue: String) {
        value = newValue
    }
}

class InlineDelegateBox<T>(var value: T) {
    inline operator fun getValue(thisRef: Any?, prop: Any?) = value
    inline operator fun setValue(thisRef: Any?, prop: Any?, newValue: T) {
        value = newValue
    }
}

class InlineBoxProvider<T>(val value: T) {
    inline operator fun provideDelegate(thisRef: Any?, prop: Any?) = InlineDelegateBox(value)
}

class InlineProvider(val value: String) {
    inline operator fun provideDelegate(thisRef: Any?, p: Any?) = DelegateBox(value)
}

class PlainProvider(val value: String) {
    operator fun provideDelegate(thisRef: Any?, p: Any?) = DelegateBox(value)
}

inline operator fun Double.provideDelegate(thisRef: Any?, prop: Any?) = this.toLong()
inline operator fun Long.getValue(thisRef: Any?, prop: Any?) = this.toInt()

val topDirectVal by InlineDelegateBox(1)
var topDirectVar by InlineDelegateBox(2)
val topBoxByProvider by InlineBoxProvider(3)
var topBoxVarByProvider by InlineBoxProvider(4)
val primitiveByProvider by 42.0

val topInline by InlineProvider("a")

val topMultilineInline
    by
    InlineProvider("b")

val topMultilinePlain
    by
    PlainProvider(passInline("c"))

var topMultilineVar
    by
    PlainProvider(passInline("w1"))

val topLazy
    by
    lazy { "d" }

class DelegateHost {
    val memberInline
        by
        InlineProvider("e")
    val memberPlain
        by
        PlainProvider(passInline("f"))
    var memberVar
        by
        PlainProvider(passInline("w2"))
    val String.memberExtInline
        by
        InlineProvider("g")

    fun checkMember(): String {
        topDirectVar = 20
        topBoxVarByProvider = 40
        topMultilineVar = "w1b"
        memberVar = "w2b"
        val ext = "recv".memberExtInline
        return "$memberInline$memberPlain$memberVar$ext"
    }
}

fun localPlainDelegate(): String {
    val singleLine by PlainProvider(passInline("h"))
    val localPlain
        by
        PlainProvider(passInline("i"))
    var localVar
        by
        PlainProvider(passInline("w3"))
    localVar = "w3b"
    return "$singleLine$localPlain$localVar"
}

fun box(): String {
    val nums = topDirectVal + topDirectVar + topBoxByProvider + topBoxVarByProvider + primitiveByProvider
    val hostResult = DelegateHost().checkMember()
    val numsAfter = topDirectVar + topBoxVarByProvider
    val got = "$nums:$numsAfter:$topInline$topMultilineInline$topMultilinePlain$topMultilineVar$topLazy$hostResult${localPlainDelegate()}"
    return if (got == "52:60:abcw1bdefw2bghiw3b") "OK" else "FAIL: $got"
}

// FIX_KOTLINC_DEFECTS: InlineObjectRenamedFieldRepeatsADeclaredName
// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the program names fields with `$`, which Native and Wasm identifiers refuse.
// An object copied into its call site renames its own outer instance beside the one a captured
// lambda holds. kotlinc numbers the new field after how many fields share its base name, which
// is a name the object already declares: the class declares `this$0$inline_fun$1` twice and the
// JVM refuses to load it.
class A(val s: String) {
    inline fun wrap(crossinline f: () -> String): () -> String = object : () -> String {
        val `this$0$inline_fun`: A = A("I")
        val `this$0$inline_fun$1`: A = A("J")
        override fun invoke() = s + f() + `this$0$inline_fun`.s + `this$0$inline_fun$1`.s
    }

    fun go(): String = wrap { s + "K" }()
}

class B(val t: String) {
    fun go(a: A): String = a.wrap { t }()
}

fun box(): String {
    val same = A("O").go()
    if (same != "OOKIJ") return "same type $same"
    val other = B("K").go(A("O"))
    if (other != "OKIJ") return "other type $other"
    return "OK"
}

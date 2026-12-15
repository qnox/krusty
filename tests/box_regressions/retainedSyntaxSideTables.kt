// WITH_STDLIB

fun discardedBeforeRetainedDefaults() {
    val first: (Pair<Int, String>, Int) -> Int = { (a: Int, _), _ -> a }
    val second = when (val subj = first(Pair(2, "x"), 0)) {
        2 -> String::class.simpleName
        else -> "other"
    }
    if (second == null) throw AssertionError("unexpected")
}

fun defaultLambdas(
    pairFn: (Pair<Int, String>) -> String = { (a: Int, b: String) -> "$a:$b" },
    unusedFn: (String) -> String = { _ -> "U" },
): String = pairFn(Pair(7, "ok")) + ":" + unusedFn("ignored")

inline fun inlineWhenAndClass(v: Int): String = when (val subj = v) {
    else -> (Int::class.simpleName ?: "") + ":" + subj
}

fun box(): String {
    discardedBeforeRetainedDefaults()
    val d = defaultLambdas()
    if (d != "7:ok:U") return "fail1:$d"
    val w = inlineWhenAndClass(42)
    if (w != "Int:42") return "fail2:$w"
    return "OK"
}

fun make(): String = "a"

fun inferred(x: String): CharSequence = run { x }
fun inferredCall(x: String): CharSequence = run { x.trim() }
fun inferredNew(x: String): CharSequence = run { StringBuilder() }
fun explicit(x: String): CharSequence = x.let<String, CharSequence> { x }
fun explicitNew(x: String): CharSequence = x.let<String, CharSequence> { StringBuilder() }
fun letInferred(x: String): CharSequence = x.let { it }
fun runReceiver(x: String): CharSequence = x.run { this }
fun withInferred(x: String): CharSequence = with(x) { this }
fun branches(x: String, b: Boolean): CharSequence = run { if (b) x else make() }
fun nested(x: String): CharSequence = run { run { x } }
fun declared(x: String): Int {
    val r: CharSequence = run { x }
    return r.length
}

fun box(): String {
    if (inferred("OK").toString() != "OK") return "inferred"
    if (inferredCall(" OK ").toString() != "OK") return "inferredCall"
    if (inferredNew("x").toString() != "") return "inferredNew"
    if (explicit("OK").toString() != "OK") return "explicit"
    if (explicitNew("x").toString() != "") return "explicitNew"
    if (letInferred("OK").toString() != "OK") return "letInferred"
    if (runReceiver("OK").toString() != "OK") return "runReceiver"
    if (withInferred("OK").toString() != "OK") return "withInferred"
    if (branches("OK", true).toString() != "OK" || branches("x", false).toString() != "a") return "branches"
    if (nested("OK").toString() != "OK") return "nested"
    if (declared("OK") != 2) return "declared"
    return "OK"
}

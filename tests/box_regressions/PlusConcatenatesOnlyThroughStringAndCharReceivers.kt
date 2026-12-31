fun box(): String {
    val s: String = "K"
    val n: String? = null
    val c = 'O'
    val concatenated = c + "" + s.let { c + it }
    if (concatenated != "OOK") return "char: " + concatenated
    if ((null + "x") != "nullx") return "null receiver"
    if ((n + "K") != "nullK") return "nullable receiver"
    return "OK"
}

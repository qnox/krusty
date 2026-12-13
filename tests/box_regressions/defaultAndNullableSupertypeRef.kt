fun fDef(x: Number, y: Int = 1): String = "$x$y"
fun takeNullable(x: Number?): String = "$x"
fun use(f: (Int) -> String): String = f(1)

fun box(): String {
    if (use(::fDef) != "11") return "f1:${use(::fDef)}"
    if (use(::takeNullable) != "1") return "f2:${use(::takeNullable)}"
    return "OK"
}

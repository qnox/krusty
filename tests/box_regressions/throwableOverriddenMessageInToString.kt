class Loud : Throwable("base") {
    override val message: String?
        get() = "override"
}

fun box(): String {
    val rendered = Loud().toString()
    if (!rendered.endsWith(": override")) return "fail " + rendered
    return "OK"
}

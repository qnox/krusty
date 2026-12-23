class Bare {
    override fun toString(): String = super.toString()
}
fun box(): String {
    val text = Bare().toString()
    return if (text.startsWith("Bare@")) "OK" else "fail:" + text
}

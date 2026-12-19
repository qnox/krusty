var log = ""
fun touch(label: String): String {
    log += label
    return "v"
}
inline var String.note: String
    get() = "g"
    set(value) { log += value }
fun box(): String {
    touch("R").note = touch("W")
    return if (log == "RWv") "OK" else log
}

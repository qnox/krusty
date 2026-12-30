// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.
// A not-null boundary checks what a `super` call returns when that result is a Java value the
// overridden declarations fix not-null, as for any other call.

class Strings : ArrayList<String>() {
    fun first(): String = super.get(0)
}

class Numbers : java.util.Vector<Int>() {
    fun first(): Int = super.get(0)
    fun held(): Int {
        val number: Int = super.get(0)
        return number
    }
    fun wide(): Long = super.get(0).toLong()
}

class Stamp : java.util.Date(0L) {
    fun text(): String = super.toString()
}

fun box(): String {
    val strings = Strings()
    strings.add("O")
    val numbers = Numbers()
    numbers.add(1)
    if (Stamp().text().isEmpty()) return "text"
    return if (strings.first() == "O" && numbers.first() == 1 && numbers.held() == 1 && numbers.wide() == 1L) "OK" else "fail"
}

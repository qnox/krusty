// MODULE: lib
// FILE: Lib.kt
package objinittargetmember

private fun asSeq(value: String): CharSequence = value

object Holder {
    val text: String = StringBuilder().append(asSeq("OK")).toString()
}

fun readHolder(): String {
    val holder = Holder
    return holder.text
}

// MODULE: main(lib)
// FILE: Main.kt
import objinittargetmember.Holder
import objinittargetmember.readHolder

fun box(): String {
    val holder = Holder
    if (holder.text != "OK") return "fail direct"
    return readHolder()
}

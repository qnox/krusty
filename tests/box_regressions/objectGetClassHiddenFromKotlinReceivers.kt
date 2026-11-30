// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: `java.lang.Object` and `java.util.ArrayList` exist only on the JVM.
class Holder(val tag: String)

class Info(val name: String)

fun Any.getClass(): Info = Info("ext")

fun Holder.describe(): String = getClass().name + ":" + tag

fun box(): String {
    val viaKotlinClass = Holder("a").describe()
    val viaString = "s".getClass().name
    val viaJavaClass = java.util.ArrayList<String>().getClass().name
    val viaGeneric = listOf(1).getClass().name
    val text = "$viaKotlinClass $viaString $viaJavaClass $viaGeneric"
    if (text != "ext:a ext ext ext") return text
    // An explicit `java.lang.Object` stays an ordinary Java class with all its members.
    val explicit = ("s" as Object).getClass()
    return if (explicit == String::class.java) "OK" else "$explicit"
}

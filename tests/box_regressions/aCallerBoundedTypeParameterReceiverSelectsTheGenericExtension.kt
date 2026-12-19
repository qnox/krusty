// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `@JvmName` is a JVM-only annotation; other targets have no equivalent.

interface Rank<S>
class Amber : Rank<Amber>
class Blue : Rank<Blue>
class Tray<T>
@JvmName("tagAmber") fun Tray<Amber>.tag(): String = "amber"
@JvmName("tagBlue") fun Tray<Blue>.tag(): String = "blue"
fun <T : Rank<T>> Tray<T>.tag(): String = "generic"
fun <T> throughWhere(value: Tray<T>): String where T : Rank<T> = value.tag()
fun <T : Rank<T>> throughInline(value: Tray<T>): String = value.tag()
fun box(): String {
if (throughWhere(Tray<Amber>()) != "generic") return "where"
if (throughInline(Tray<Blue>()) != "generic") return "inline"
if (Tray<Amber>().tag() != "amber") return "concrete"
return "OK"
}

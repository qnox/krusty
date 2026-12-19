abstract class Printer {
abstract fun println(vararg objects: Any?): Printer
}
abstract class IndentingPrinter : Printer() {
abstract override fun println(vararg objects: Any?): Printer
}
class ConsolePrinter : IndentingPrinter() {
var lines: Int = 0
override fun println(vararg objects: Any?): Printer {
lines += objects.size
return this
}
}
interface Logger {
fun log(vararg msgs: String): Int
}
interface Greeter {
fun greet(vararg names: String): Int = names.size
}
interface FriendlyGreeter : Greeter
open class OpenBase {
open fun write(vararg bytes: Int): Int = bytes.size
}
class OpenDerived : OpenBase() {
override fun write(vararg bytes: Int): Int = bytes.size + 1
}
fun box(): String {
val printer = ConsolePrinter()
printer.println("a", "b")
val logger = object : Logger {
override fun log(vararg msgs: String): Int = msgs.size
}
val greeter = object : Greeter {}
val friendly = object : FriendlyGreeter {}
val total = printer.lines + logger.log("x", "y", "z") + greeter.greet("g") + friendly.greet("h") + OpenDerived().write(1, 2)
return if (total == 10) "OK" else "fail: " + total
}

// WITH_REFLECT
// TARGET_BACKEND: JVM_IR, NATIVE
// PLATFORM-SPECIFIC: `KCallable.returnType` is declared by the JVM and Native reflection APIs only: kotlinc-wasm
// rejects it as an unresolved reference, so Wasm is outside this program.
import kotlin.reflect.KCallable
import kotlin.reflect.typeOf

fun compute(input: Int): List<String?>? = error("function ran: $input")
val stored: Int?
    get() = error("property ran")

fun box(): String {
    val function: KCallable<*> = ::compute
    val property: KCallable<*> = ::stored
    if (function.returnType != typeOf<List<String?>?>()) return "function return type"
    if (property.returnType != typeOf<Int?>()) return "property return type"
    return "OK"
}

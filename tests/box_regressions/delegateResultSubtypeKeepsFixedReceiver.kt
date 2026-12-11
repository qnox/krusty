// A read-only delegate whose `getValue` result is already a subtype of the property's type keeps
// the type its own call fixed, even when an invariant type argument differs in nullability
// (`val url: String? by argument(..).help(..)` over a `PA<String, String>`).
import kotlin.reflect.KProperty

class ProcessedArgument<AllT, ValueT>(val v: ValueT)

fun argument(name: String = "", help: String = ""): ProcessedArgument<String, String> = ProcessedArgument("OK")

fun <AllT, ValueT> ProcessedArgument<AllT, ValueT>.help(help: String): ProcessedArgument<AllT, ValueT> = this
fun <AllT, ValueT> ProcessedArgument<AllT, ValueT>.help(help: () -> String): ProcessedArgument<AllT, ValueT> = this

operator fun <AllT, ValueT> ProcessedArgument<AllT, ValueT>.provideDelegate(thisRef: Any, prop: KProperty<*>) = this
operator fun <AllT, ValueT> ProcessedArgument<AllT, ValueT>.getValue(thisRef: Any, prop: KProperty<*>): AllT = v as AllT

class Main {
    val url: String? by argument(name = "url").help("Remote resource URL")
}

fun box(): String {
    return Main().url ?: "null"
}

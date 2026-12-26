// A dependency body holds a reference to an extension function, whose type kotlinc writes as the
// reflective function class applied to the receiver and the parameters, marked as an extension
// function type. The library returns it from its lowered body; the program invokes it.
// MODULE: lib
import kotlin.reflect.KFunction1
import kotlin.reflect.KFunction2

class Module(val name: String)

fun Module.describe(): String = "module $name"

fun Module.join(other: Module): String = "$name+${other.name}"

fun pick(): KFunction1<Module, String> = Module::describe

fun pickJoin(): KFunction2<Module, Module, String> = Module::join

// MODULE: main(lib)
fun box(): String {
    if (pick()(Module("b")) != "module b") return "pick: ${pick()(Module("b"))}"
    if (pickJoin()(Module("c"), Module("d")) != "c+d") return "join"
    return "OK"
}

// A generic member of a dependency class whose result formal only a lambda argument fixes
// (`job: (T1) -> T2` returning `Box<T2>`) is checked at the lambda's result, so the call is
// instantiated at `Box<Int>` and the parameters it passes are `() -> Int` and `(Int) -> Int`.
// MODULE: lib
enum class Mode { SAFE, UNSAFE }

class Box<T>(val value: T)

class Runner {
    fun <T1, T2> exec(mode: Mode, producer: () -> T1, job: (T1) -> T2): Box<T2> = Box(job(producer()))
}

// MODULE: main(lib)
// The caller's own type parameter in the lambda's result is evidence too.
fun <X> pass(runner: Runner, x: X): X = runner.exec(Mode.SAFE, { x }) { it }.value

fun box(): String {
    if (pass(Runner(), "carried") != "carried") return "generic caller"
    val boxed = Runner().exec(Mode.SAFE, { 20 }) { it + 1 }
    if (boxed.value != 21) return "value ${boxed.value}"
    val text = Runner().exec(Mode.UNSAFE, { "a" }) { it + "b" }
    if (text.value.length != 2) return "text ${text.value}"
    return "OK"
}

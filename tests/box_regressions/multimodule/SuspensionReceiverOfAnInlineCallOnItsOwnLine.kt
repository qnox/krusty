// An inline-only call whose receiver is a suspension, written on its own line: kotlinc moves the
// receiver's code in place after the call's line and nop, so the table starts with the call's line.
// MODULE: lib
package lib

class Shell {
    suspend fun run(command: String): String = command
    suspend fun result(command: String): Output = Output(command)
}

class Output(val text: String)

// MODULE: main(lib)
import lib.*
import kotlin.coroutines.*

suspend fun trimmed(shell: Shell, name: String): String {
    val value =
        shell
            .run("  $name  ")
            .trim()
    return value
}

suspend fun trimmedProperty(shell: Shell, name: String): String? {
    val value =
        shell
            .result("  $name  ")
            .text
            .trim()
            .takeIf { it.isNotEmpty() }
    return value
}

fun box(): String {
    var first = ""
    var second: String? = null
    suspend {
        first = trimmed(Shell(), "a")
        second = trimmedProperty(Shell(), "b")
    }.startCoroutine(Continuation(EmptyCoroutineContext) { })
    return if (first == "a" && second == "b") "OK" else "FAIL $first $second"
}

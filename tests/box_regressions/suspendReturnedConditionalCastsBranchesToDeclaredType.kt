// A suspend function returns its result as an erased `Object`, but a returned conditional's
// branches are still cast to the type the function declares, as they are in a plain function:
// `new Sud; invokespecial; checkcast Obs` in each branch.
import kotlin.coroutines.*

sealed interface Observed {
    class Sudoers(val present: Boolean, val content: String = "") : Observed
}

interface Shell {
    suspend fun run(command: String): String
}

class Planner {
    suspend fun observe(shell: Shell): Observed {
        val result = shell.run("cat")
        return if (result.isEmpty()) Observed.Sudoers(present = false)
        else Observed.Sudoers(present = true, content = result)
    }

    suspend fun whenForm(shell: Shell): Observed {
        val result = shell.run("cat")
        return when {
            result.isEmpty() -> Observed.Sudoers(present = false)
            else -> Observed.Sudoers(present = true, content = result)
        }
    }

    suspend fun expressionBody(shell: Shell): Observed =
        if (shell.run("cat").isEmpty()) Observed.Sudoers(present = false) else Observed.Sudoers(present = true)
}

fun <T> run(block: suspend () -> T): T {
    var result: Result<T>? = null
    block.startCoroutine(Continuation(EmptyCoroutineContext) { result = it })
    return result!!.getOrThrow()
}

fun box(): String {
    val empty = object : Shell { override suspend fun run(command: String) = "" }
    val full = object : Shell { override suspend fun run(command: String) = "x" }
    val planner = Planner()
    val seen = listOf(
        run { planner.observe(empty) }, run { planner.observe(full) },
        run { planner.whenForm(empty) }, run { planner.whenForm(full) },
        run { planner.expressionBody(empty) }, run { planner.expressionBody(full) },
    ).map { if (it is Observed.Sudoers) it.present else null }
    return if (seen == listOf(false, true, false, true, false, true)) "OK" else "$seen"
}

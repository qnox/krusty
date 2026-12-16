// A dependency body that tests for a sealed interface private to its library file and calls a
// member of it installs the interface although it lists sealed subclasses. On Native and Wasm the
// body is lowered from the library's KLIB.
// MODULE: lib
private sealed interface Outcome {
    fun value(): Int
}

private class Success(val result: Int) : Outcome {
    override fun value(): Int = result
}

private class Failure : Outcome {
    override fun value(): Int = -1
}

fun success(result: Int): Any = Success(result)

fun failure(): Any = Failure()

fun valueOf(outcome: Any): Int = if (outcome is Outcome) outcome.value() else -2

// MODULE: main(lib)
fun box(): String {
    if (valueOf(success(4)) != 4) return "success: ${valueOf(success(4))}"
    if (valueOf(failure()) != -1) return "failure: ${valueOf(failure())}"
    if (valueOf("text") != -2) return "other: ${valueOf("text")}"
    return "OK"
}

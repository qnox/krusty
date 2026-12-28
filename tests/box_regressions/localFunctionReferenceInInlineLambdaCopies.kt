// A reference to a local function that captures a local, written inside an inline lambda and
// passed on as a function value.
private fun joinFirstThree(at: (Int) -> String): String = at(0) + at(1) + at(2)

private fun spell(): String = run {
    val letters = arrayOf("O", "", "K")

    fun letterAt(index: Int) = letters[index]

    return@run joinFirstThree(::letterAt)
}

fun box(): String = spell()

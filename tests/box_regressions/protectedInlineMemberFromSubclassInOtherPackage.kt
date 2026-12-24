// WITH_STDLIB
// MODULE: lib
package printer.base

class Settings(val sortDeclarations: Boolean)

open class Counter {
    protected var total: Int = 0
    protected fun bump(by: Int): Int = by + 1
}

abstract class Printer(protected val settings: Settings) : Counter() {
    protected var rendered: Int = 0

    protected inline fun <T : Any> List<T>.sortIfNeeded(sorter: (List<T>) -> List<T>): List<T> {
        rendered += size
        total += bump(size)
        return if (settings.sortDeclarations) sorter(this) else this
    }

    protected open fun sortNames(names: List<String>): List<String> = names

    protected fun counts(): String = "$rendered/$total"
}

// MODULE: main(lib)
package printer.sub

import printer.base.*

class SortingPrinter(settings: Settings) : Printer(settings) {
    override fun sortNames(names: List<String>): List<String> {
        val result = ArrayList<String>()
        for (name in names) result.add(0, name)
        return result
    }

    private fun StringBuilder.render(names: List<String>) {
        names.sortIfNeeded { sortNames(it) }.forEach { append(it) }
    }

    fun render(names: List<String>): String = StringBuilder().apply { render(names) }.toString()

    fun renderWithLambda(names: List<String>): String =
        names.sortIfNeeded { it }.joinToString("")

    fun report(): String = counts()
}

fun box(): String {
    val printer = SortingPrinter(Settings(true))
    if (printer.render(listOf("O", "K")) != "KO") return "fail reference"
    if (printer.renderWithLambda(listOf("O", "K")) != "OK") return "fail lambda"
    if (printer.report() != "4/6") return "fail counts: " + printer.report()
    return "OK"
}

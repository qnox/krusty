// WITH_STDLIB
// A dependency's template concatenated with a literal, which its KLIB serializes as a template
// nested in another, from another module.
// MODULE: lib
// FILE: Library.kt
package fixture

class Task(private val name: String) {
    override fun toString(): String = "Task($name)"

    fun report(code: Int): String =
        "Failure in $this with $code. " + "Please report this incident"
}

fun describe(first: Int, second: String): String = "[$first:" + "$second]"

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val report = Task("io").report(7)
    if (report != "Failure in Task(io) with 7. Please report this incident") return "fail: $report"
    val described = describe(1, "two")
    if (described != "[1:two]") return "fail: $described"
    return "OK"
}

// A `||` condition whose then-branch returns from an inlined lambda: the first operand jumps to
// the `goto` that leaves the inlined body, so that jump's label stays between the last operand's
// jump and the `goto`, and kotlinc's negated-jumps step leaves the pair alone:
// `if_acmpeq next; goto end`, not `if_acmpne end`.
fun box(): String {
    val a: Any? = "a"
    val b: Any? = "c"
    val failure = IllegalStateException("failure")
    run {
        if (a !== "a" || b !== "q") return@run
        throw failure
    }
    return "OK"
}

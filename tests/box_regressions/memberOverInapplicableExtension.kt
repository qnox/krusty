// An inapplicable extension on the inner receiver yields to an applicable member of the enclosing
// classifier. `exercise` runs that call, and the value comes from the member's lambda, so the
// selected declaration is the one that ran (kotlinc 2.4.21).

object Utils {
    class Updater
    class Scope
    interface Session

    private fun search(updater: Updater, block: () -> String): String = block()

    fun Scope.search(session: Session, block: () -> String): String = block()

    fun Scope.go(updater: Updater): String = search(updater) { "member" }

    fun exercise(): String = Scope().go(Updater())
}

fun box(): String {
    val got = Utils.exercise()
    return if (got == "member") "OK" else got
}

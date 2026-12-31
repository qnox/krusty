// A property typed `Unit` takes any `Unit` value: a parameter, a call's result, or `Unit` itself.

var log = ""

fun note(text: String) {
    log += text
}

open class Kept {
    open var kept: Unit = Unit
    open val counted: Unit get() = note("c")
    open fun same(value: Unit): Unit = value
}

class Logged : Kept() {
    override var kept: Unit
        get() = super.kept
        set(value) {
            note("s")
            super.kept = value
        }

    fun keep(value: Unit) {
        this.kept = value
        kept = value
        super.kept = value
    }

    override fun same(value: Unit): Unit = super.same(value)

    fun copy(): Boolean {
        super.kept = super.counted
        val same = super.same(super.counted)
        return super.kept == Unit && same == Unit
    }
}

var top: Unit = Unit

fun box(): String {
    val logged = Logged()
    logged.keep(Unit)
    logged.kept = note("n")
    logged.kept = Unit
    val given = note("g")
    logged.kept = given
    val kept: Kept = logged
    kept.kept = given
    top = given
    top = note("t")
    if (log != "ssnssgsst") return log
    if (!logged.copy() || log != "ssnssgsstcc") return "copy: $log"
    val read = logged.kept
    val other = top
    return if (read == Unit && other == Unit) "OK" else "kept: $read, $other"
}

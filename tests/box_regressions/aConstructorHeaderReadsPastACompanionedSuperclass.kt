open class WithCompanion(val owner: String, val tag: String) {
    companion object {
        val suffix = "c"
    }
}

interface Command {
    val name: String
    companion object
}

abstract class Impl(override val name: String) : Command

class Host {
    val owner: String = "o"
    val name: String get() = "n"
    fun anonymous(): String = (object : WithCompanion(owner, suffix) {}).let { it.owner + it.tag }
    fun throughInterface(): String = (object : Impl(name) {}).name

    inner class Member : WithCompanion(owner, suffix)

    fun local(): String {
        class Local : WithCompanion(owner, suffix)
        return Local().owner + Member().owner
    }
}

object Holder {
    val owner: String = "h"
    class Nested : WithCompanion(owner, suffix)
}

class Outer {
    companion object {
        val owner: String = "k"
    }
    class Nested : WithCompanion(owner, suffix)
}

fun box(): String {
    val h = Host()
    val got = h.anonymous() + h.throughInterface() + h.local() + Holder.Nested().owner + Outer.Nested().owner
    return if (got == "ocnoohk") "OK" else "fail: $got"
}

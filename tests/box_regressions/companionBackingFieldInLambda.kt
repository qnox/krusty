fun <T> eval(fn: () -> T) = fn()

class Holder {
    companion object {
        val pubProp: String = "O"
            get() = eval { field } + "K"

        private val privProp: String = "O"

        lateinit var lateProp: String

        fun readPriv(): String = eval { privProp } + "K"

        fun probeLate(): Boolean = ::lateProp.isInitialized
    }

    fun readPrivFromOuterLambda(): String = eval { privProp } + "K"
}

fun box(): String {
    if (Holder.pubProp != "OK") return "fail pub"
    if (Holder.readPriv() != "OK") return "fail priv"
    if (Holder().readPrivFromOuterLambda() != "OK") return "fail outer priv"
    if (Holder.probeLate()) return "fail late before"
    Holder.lateProp = "K"
    if (!Holder.probeLate()) return "fail late after"
    return "OK"
}

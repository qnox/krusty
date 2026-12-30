import kotlin.reflect.KProperty

// A call to a member a class gets by delegation keeps its target when the class gains methods ahead
// of the forwarder: an annotated property's marker and a delegated property's reflection accessor.

interface Holder {
    val value: String
    fun suffix(): String
}

class Impl(override val value: String) : Holder {
    override fun suffix(): String = "K"
}

annotation class Mark

object Delegate {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): String = "d"
}

class BesideAnnotatedProperty : Holder by Impl("O") {
    @Mark
    val marked: String get() = "m"

    fun read(): String = value + suffix()
}

class BesideDelegatedProperty : Holder by Impl("O") {
    val delegated: String by Delegate

    fun read(): String = value + suffix() + delegated
}

fun box(): String {
    val annotated = BesideAnnotatedProperty().read()
    if (annotated != "OK") return "annotated: $annotated"
    val delegated = BesideDelegatedProperty().read()
    if (delegated != "OKd") return "delegated: $delegated"
    return "OK"
}

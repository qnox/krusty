open class Holder(val text: String)

open class Base {
    open fun name(): String = "base"
    open val tag: String get() = "tag"
}

class Outer : Base() {
    override fun name(): String = "outer"
    override val tag: String get() = "other"
    fun viaCall(): Holder = object : Holder(super.name()) {}
    fun viaProperty(): Holder = object : Holder(super.tag) {}
}

fun nested(): Holder {
    val base =
        object : Base() {
            override fun name(): String = "anonymous"
            fun wrap(): Holder = object : Holder(super.name()) {}
        }
    return base.wrap()
}

fun box(): String {
    val result = Outer().viaCall().text + Outer().viaProperty().text + nested().text
    return if (result == "basetagbase") "OK" else result
}

// `override` without `final` is open. A final class cannot be extended, so the member is final
// and may declare an explicit backing field. A read through the open supertype returns that field.
open class Base {
    open val x: Int? = null
}

class Child : Base() {
    override val x: Int?
        field = 0
}

fun box(): String {
    val base: Base = Child()
    return if (base.x == 0) "OK" else "Fail:${base.x}"
}

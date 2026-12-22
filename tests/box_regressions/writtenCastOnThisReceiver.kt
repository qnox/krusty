// WITH_STDLIB

open class Base {
    fun <T : Base> castThisToTypeParam(): T = this as T
    fun castThisToSelf(): Base = this as Base
    fun <T : Base> castThisNullable(): T? = this as T?
    fun <T : Base> castParamToTypeParam(other: Base): T = other as T
    fun safeCastThis(): Base? = this as? Base
    fun castThisInLambda(): () -> Base = { this as Base }

    inline fun <reified T> castParamInReified(other: Base): Base {
        if (other is T) return other as Base
        return other as Base
    }
}

fun box(): String {
    val b = Base()
    val a: Base = b.castThisToTypeParam()
    val c: Base = b.castThisToSelf()
    val d: Base? = b.castThisNullable()
    val e: Base = b.castParamToTypeParam(b)
    val f: Base? = b.safeCastThis()
    val g: Base = b.castThisInLambda()()
    val h: Base = b.castParamInReified<String>(b)
    return if (a === b && c === b && d === b && e === b && f === b && g === b && h === b) {
        "OK"
    } else {
        "FAIL"
    }
}

interface Expression<T>

class Column<T>(val value: T) : Expression<T>

class Op<T> : Expression<T> {
    companion object {
        fun <T> nullOp(): Op<T> = Op()
    }
}

// The receiver-specific overload takes the value itself; only the general one takes an expression.
infix fun <T> Column<T>.eq(t: T): String = "value"

infix fun <T, S : T?> Expression<in S>.eq(other: Expression<in S>): String = "expression"

fun <T> nothing(): Op<T> = Op()

fun box(): String {
    val column = Column<Int?>(null)
    val viaCompanion = column eq Op.nullOp()
    if (viaCompanion != "expression") return "companion producer: $viaCompanion"
    val viaFunction = column eq nothing()
    if (viaFunction != "expression") return "function producer: $viaFunction"
    val viaValue = column eq 1
    if (viaValue != "value") return "value: $viaValue"
    return "OK"
}

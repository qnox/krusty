sealed class Op {
    class A(val v: Int) : Op()
    class B : Op()
}

fun exhaustive(ops: List<Op>): Boolean =
    ops.any { op ->
        when (op) {
            is Op.A -> op.v > 1
            is Op.B -> true
        }
    }

fun withElse(ops: List<Op>): Boolean =
    ops.any { op ->
        when (op) {
            is Op.A -> op.v > 1
            else -> true
        }
    }

fun mapped(ops: List<Op>): Int =
    ops.map { op ->
        when (op) {
            is Op.A -> op.v
            is Op.B -> 2
        }
    }.sum()

fun box(): String {
    if (!exhaustive(listOf(Op.A(0), Op.B()))) return "fail exhaustive"
    if (exhaustive(listOf(Op.A(0)))) return "fail exhaustive none"
    if (!withElse(listOf(Op.B()))) return "fail withElse"
    if (withElse(listOf(Op.A(0)))) return "fail withElse none"
    if (mapped(listOf(Op.A(5), Op.B())) != 7) return "fail mapped"
    return "OK"
}

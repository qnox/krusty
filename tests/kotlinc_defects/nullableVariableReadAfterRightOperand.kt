// `==` evaluates its left operand first. With a nullable value class variable on the left, the
// JVM kotlinc reads it only after the right operand has run, and so compares the value the right
// operand assigned.
@JvmInline
value class Id(val number: Int)

fun unsigned(assign: Boolean): Boolean {
    var left: UInt? = 1u
    return left == if (assign) {
        left = 2u
        1u
    } else {
        1u
    }
}

fun unsignedNotEqual(assign: Boolean): Boolean {
    var left: ULong? = 1uL
    return left != if (assign) {
        left = 2uL
        1uL
    } else {
        1uL
    }
}

fun declared(assign: Boolean): Boolean {
    var left: Id? = Id(1)
    return left == if (assign) {
        left = Id(2)
        Id(1)
    } else {
        Id(1)
    }
}

fun captured(): Boolean {
    var left: UInt? = 1u
    return left == run {
        left = 2u
        1u
    }
}

fun capturedDeclared(): Boolean {
    var left: Id? = Id(1)
    return left == run {
        left = Id(2)
        Id(1)
    }
}

fun box(): String {
    val answers = "${unsigned(true)} ${unsignedNotEqual(true)} ${declared(true)} " +
        "${captured()} ${capturedDeclared()}"
    return if (answers == "true false true true true") "OK" else answers
}

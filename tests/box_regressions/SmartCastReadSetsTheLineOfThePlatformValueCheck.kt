// WITH_STDLIB
// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: the line rows of the implicit not-null check are JVM bytecode.

import java.util.Optional

class Reply(
    val completed: Boolean,
    val owner: String? = null,
)

fun smartCastInTheFirstArm(owner: String?): Optional<Reply> {
    return if (owner != null) {
        Optional.of(Reply(true, owner))
    } else {
        Optional.of(Reply(false, owner))
    }
}

fun smartCastOnAnotherLine(owner: String?): Optional<Reply> {
    return if (owner != null) {
        Optional.of(
            Reply(
                true,
                owner,
            ),
        )
    } else {
        Optional.of(Reply(false))
    }
}

fun noSmartCast(owner: String?): Optional<Reply> {
    return if (owner != null) {
        Optional.of(Reply(true, "x"))
    } else {
        Optional.of(Reply(false))
    }
}

fun box(): String {
    if (smartCastInTheFirstArm("a").get().owner != "a") return "first"
    if (smartCastInTheFirstArm(null).get().completed) return "second"
    if (smartCastOnAnotherLine("b").get().owner != "b") return "third"
    if (smartCastOnAnotherLine(null).get().completed) return "fourth"
    if (!noSmartCast("c").get().completed) return "fifth"
    return "OK"
}

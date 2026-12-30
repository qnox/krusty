// WITH_STDLIB
// A constructor taking a value class is named in metadata by its marker accessor, except a private
// one and a sealed class's, which record the erased constructor.

OPTIONAL_JVM_INLINE_ANNOTATION
value class Code(val value: Int)

sealed class Primary(val code: Code)

sealed class Secondary {
    var total = 0

    constructor(code: Code) {
        total = code.value
    }
}

class Hidden(var text: String) {
    private constructor(code: Code) : this(if (code.value == 1) "K" else "fail")

    companion object {
        fun of(value: Int): Hidden = Hidden(Code(value))
    }
}

class FromPrimary : Primary(Code(2))

class FromSecondary : Secondary(Code(3))

fun box(): String {
    val total = FromPrimary().code.value + FromSecondary().total
    return if (total == 5) "O" + Hidden.of(1).text else "fail"
}

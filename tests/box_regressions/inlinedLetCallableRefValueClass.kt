OPTIONAL_JVM_INLINE_ANNOTATION
value class IntVal(val x: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class RefVal(val value: Any)

OPTIONAL_JVM_INLINE_ANNOTATION
value class AnyGeneric<T>(val value: T)

object Foo {
    var log = ""

    fun fooInt(value: IntVal) {
        log += "fooInt:${value.x};"
    }

    fun barInt(value: IntVal?) {
        log += "barInt:${value?.x};"
    }

    fun barRef(value: RefVal?) {
        log += "barRef:${value?.value};"
    }

    fun fooGeneric(value: AnyGeneric<String?>) {
        log += if (value.value == "OK") "fooGeneric:OK;" else "fooGeneric:bad;"
    }

    fun barGeneric(value: AnyGeneric<String?>?) {
        log += "barGeneric:${value?.value};"
    }
}

fun exercise() {
    IntVal(42).let(Foo::fooInt)
    IntVal(42).let(Foo::barInt)
    null.let(Foo::barRef)
    AnyGeneric<String?>("OK").let(Foo::fooGeneric)
    AnyGeneric<String?>("OK").let(Foo::barGeneric)
}

fun box(): String {
    Foo.log = ""
    exercise()
    val expected = "fooInt:42;barInt:42;barRef:null;fooGeneric:OK;barGeneric:OK;"
    return if (Foo.log == expected) "OK" else "fail: ${Foo.log}"
}

// WITH_STDLIB

// MODULE: lib
// FILE: lib.kt

fun starParameterAndResult(block: Function1<*, *>) {}

fun nothingParameter(block: Function1<Nothing, Any?>) {}

fun outNothingParameter(block: Function1<Nothing, String?>) {}

// MODULE: main(lib)
// FILE: main.kt

fun box(): String {
    starParameterAndResult { value -> value }
    nothingParameter { value -> value }
    outNothingParameter { value -> value }
    return "OK"
}

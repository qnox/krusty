// WITH_STDLIB
// MODULE: lib
package lib

fun decodeValue(value: String): Any {
    return when (value[0]) {
        'F' -> String::toFloat
        'B' -> String::toBoolean
        'I' -> String::toInt
        else -> throw IllegalArgumentException("Unexpected value prefix: ${value[0]}")
    }(value.substring(2))
}

// MODULE: main(lib)
import lib.*

fun box(): String {
    if (decodeValue("I:42") != 42) return "int"
    if (decodeValue("F:1.5") != 1.5f) return "float"
    if (decodeValue("B:true") != true) return "boolean"
    return "OK"
}

// WITH_STDLIB
// MODULE: lib
// FILE: Lib.kt
package lib

fun byteFromUByte(value: UByte): Byte = value.toByte()

fun shortFromUShort(value: UShort): Short = value.toShort()

fun boundaryBytes(): String =
    "${byteFromUByte(0x00u)},${byteFromUByte(0x7Fu)},${byteFromUByte(0x80u)},${byteFromUByte(0xFFu)}"

fun boundaryShorts(): String =
    "${shortFromUShort(0x0000u)},${shortFromUShort(0x7FFFu)},${shortFromUShort(0x8000u)},${shortFromUShort(0xFFFFu)}"

// MODULE: main(lib)
// FILE: Main.kt
fun box(): String {
    val bytes = lib.boundaryBytes()
    if (bytes != "0,127,-128,-1") return "bytes: $bytes"
    val shorts = lib.boundaryShorts()
    if (shorts != "0,32767,-32768,-1") return "shorts: $shorts"
    return "OK"
}

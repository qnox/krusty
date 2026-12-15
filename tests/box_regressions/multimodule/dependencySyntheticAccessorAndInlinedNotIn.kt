// MODULE: lib
// FILE: Lib.kt
package accessornotin

class SecretBox(private val secret: Int) {
    private fun step(x: Int): Int = x + secret

    internal inline fun readWithAccess(x: Int): Int = step(x) * 2
}

class Band(val lo: Int, val hi: Int) {
    inline operator fun contains(x: Int): Boolean = x >= lo && x <= hi
}

fun evalBoxAndBand(box: SecretBox, band: Band, x: Int, y: Int): Boolean {
    val computed = box.readWithAccess(x)
    return (computed == 14) && (y !in band)
}

// MODULE: main(lib)
// FILE: Main.kt
import accessornotin.Band
import accessornotin.SecretBox
import accessornotin.evalBoxAndBand

fun box(): String {
    val box = SecretBox(4)
    val band = Band(10, 20)
    if (!evalBoxAndBand(box, band, 3, 5)) return "fail outside"
    if (evalBoxAndBand(box, band, 3, 15)) return "fail inside"
    if (evalBoxAndBand(box, band, 2, 5)) return "fail value"
    return "OK"
}

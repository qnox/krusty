// MODULE: lib
package lib

class DepHost {
    fun mem(a: Int, b: Long): String = "${a}_${b}"
    fun Double.memExt(a: Int, b: Long): String = "${this.toInt()}_${a}_${b}"
}

fun Double.depExt(a: Int, b: Long): String = "${this.toInt()}_${a}_${b}"
fun mkDouble(): Double = 1.0
fun mkHost(): DepHost = DepHost()
// MODULE: main(lib)
import lib.*

fun box(): String {
    val hVal = DepHost()
    var hVar = DepHost()
    val dVal = 1.0
    var dVar = 1.0
    val r1 = 1.0.depExt(b = { 2L }(), a = { 1 }())
    val r2 = dVal.depExt(b = { 2L }(), a = { 1 }())
    val r3 = dVar.depExt(b = { 2L }(), a = { 1 }())
    val r4 = mkDouble().depExt(b = { 2L }(), a = { 1 }())
    val r5 = hVal.mem(b = { 2L }(), a = { 1 }())
    val r6 = hVar.mem(b = { 2L }(), a = { 1 }())
    val r7 = mkHost().mem(b = { 2L }(), a = { 1 }())
    val r8 = with(hVal) { dVal.memExt(b = { 2L }(), a = { 1 }()) }
    val r9 = with(hVal) { dVar.memExt(b = { 2L }(), a = { 1 }()) }
    val r10 = with(mkHost()) { mkDouble().memExt(b = { 2L }(), a = { 1 }()) }
    val all = "$r1|$r2|$r3|$r4|$r5|$r6|$r7|$r8|$r9|$r10"
    val exp = "1_1_2|1_1_2|1_1_2|1_1_2|1_2|1_2|1_2|1_1_2|1_1_2|1_1_2"
    return if (all == exp) "OK" else "fail: $all"
}

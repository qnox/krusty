// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.

import java.util.concurrent.locks.ReentrantLock
import kotlin.concurrent.withLock
val log = StringBuilder()
class Lk : ReentrantLock() { override fun unlock() { log.append("u"); super.unlock() } }
fun firstEven(l: Lk, xs: List<Int>): Int {
for (x in xs) { l.withLock { if (x < 0) continue; if (x % 2 == 0) return x } }
return -1
}
fun breaks(l: Lk, xs: List<Int>): Int {
var r = 0
for (x in xs) { l.withLock { if (x == 3) break; r += x } }
return r
}
fun monitor(a: Any, xs: List<Int>): String {
var r = ""
for (x in xs) { synchronized(a) { if (x == 2) continue; if (x == 4) break; r += x } }
return r + Thread.holdsLock(a)
}
fun callerFinally(l: Lk, xs: List<Int>): Int {
var n = 0
for (x in xs) {
try { l.withLock { if (x == 1) continue; if (x == 3) break; n += x } } finally { log.append("o") }
}
return n
}
fun labeled(l: Lk, rows: List<List<Int>>): Int {
var n = 0
outer@ for (row in rows) {
for (x in row) { l.withLock { if (x < 0) continue@outer; if (x == 0) break@outer; n += x } }
}
return n
}
fun nested(l: Lk, a: Any, xs: List<Int>): String {
var r = ""
for (x in xs) { l.withLock { synchronized(a) { if (x == 2) continue; if (x == 3) break; r += x } } }
return r + Thread.holdsLock(a)
}
fun ownFinally(l: Lk, xs: List<Int>): Int {
var n = 0
for (x in xs) { l.withLock { try { if (x == 2) continue; if (x == 3) break; n += x } finally { log.append("f") } } }
return n
}
fun whileLoop(l: Lk, limit: Int): Int {
var i = 0
var n = 0
while (i < limit) { i++; l.withLock { if (i % 2 == 0) continue; n += i } }
return n
}
fun box(): String {
val l = Lk()
val a = Any()
val r = StringBuilder()
r.append(firstEven(l, listOf(1, -3, 4, 5))).append(' ')
r.append(breaks(l, listOf(1, 2, 3, 4))).append(' ')
r.append(monitor(a, listOf(1, 2, 3, 4, 5))).append(' ')
r.append(callerFinally(l, listOf(1, 2, 3, 4))).append(' ')
r.append(labeled(l, listOf(listOf(1, 2), listOf(3, -1, 7), listOf(4, 0, 9), listOf(8)))).append(' ')
r.append(nested(l, a, listOf(1, 2, 3, 4))).append(' ')
r.append(ownFinally(l, listOf(1, 2, 3, 4))).append(' ')
r.append(whileLoop(l, 6)).append(' ')
r.append(l.isLocked).append(' ').append(log)
val expected = "4 3 13false 2 10 1false 1 9 false uuuuuuuouououuuuuuuuufufufuuuuuuu"
return if (r.toString() == expected) "OK" else r.toString()
}

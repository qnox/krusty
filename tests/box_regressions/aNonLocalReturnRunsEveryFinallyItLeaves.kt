// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util` reaches a JDK or JVM-only API; other targets have no equivalent.

import java.util.concurrent.locks.ReentrantLock
import java.util.concurrent.locks.ReentrantReadWriteLock
import kotlin.concurrent.withLock
import kotlin.concurrent.write
val log = StringBuilder()
class Lk : ReentrantLock() { override fun unlock() { log.append("u"); super.unlock() } }
fun nested(a: Any, b: Any, x: String?): String {
synchronized(a) { synchronized(b) { if (x == null) return "n" } }
return x!!
}
fun ownFinally(l: Lk, x: Int): Int {
l.withLock { try { if (x > 0) return x } finally { log.append("f") } }
return -1
}
fun wide(l: Lk, x: Long): Long { l.withLock { if (x > 0) return x * 2 }; return 0L }
fun unit(l: Lk, x: Int) { l.withLock { if (x > 0) return }; log.append("a") }
fun rw(l: ReentrantReadWriteLock, x: Int): Int { l.write { if (x > 0) return x + 1 }; return 0 }
fun always(l: Lk): String { l.withLock { return "always" } }
fun loop(l: Lk, xs: List<Int>): Int { for (x in xs) { l.withLock { if (x == 3) return x } }; return -1 }
fun outer(l: Lk, x: Int): Int { try { l.withLock { if (x > 0) return x } } finally { log.append("o") }; return 0 }
fun outerAlways(l: Lk): Int { try { l.withLock { return 4 } } finally { log.append("o") } }
fun box(): String {
val l = Lk()
val r = StringBuilder()
r.append(nested(Any(), Any(), null)).append(nested(Any(), Any(), "y"))
r.append(ownFinally(l, 5)).append(ownFinally(l, -5))
r.append(wide(l, 3L))
unit(l, 1); unit(l, 0)
val rwl = ReentrantReadWriteLock()
r.append(rw(rwl, 1)).append(rw(rwl, 0)).append(rwl.isWriteLocked)
r.append(always(l)).append(loop(l, listOf(1, 2, 3, 4)))
r.append(outer(l, 1)).append(outer(l, 0)).append(outerAlways(l))
r.append(l.isLocked).append(" ").append(log)
val result = r.toString()
return if (result == "ny5-1620falsealways3104false fufuuuuauuuuuououo") "OK" else "fail: $result"
}

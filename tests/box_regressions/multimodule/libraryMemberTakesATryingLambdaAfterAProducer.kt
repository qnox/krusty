// MODULE: lib
// FILE: lib.kt
package fixtures

class Box<T>(val value: T)

class Runner {
    fun <T1, T2> run(producer: () -> T1, job: (T1) -> T2): Box<T2> = Box(job(producer()))
}

// MODULE: main(lib)
// FILE: main.kt
import fixtures.*

fun box(): String {
    val length = Runner().run({ "abc" }) { x -> try { x.length } catch (e: Exception) { -1 } }.value
    val next = Runner().run({ 1 }) { x -> try { x + 1 } catch (e: Exception) { -1 } }.value
    val text = Runner().run({ "ab" }) { x -> try { x } catch (e: Exception) { "" } }.value
    val first = Runner().run({ "cd" }) { x -> try { x.first() } catch (e: Exception) { 'z' } }.value
    val maybe: Runner? = Runner()
    val safe = maybe?.run({ "abcd" }) { x -> try { x.length } catch (e: Exception) { -1 } }?.value
    val result = "$length $next ${text.length} $first $safe"
    return if (result == "3 2 2 c 4") "OK" else result
}

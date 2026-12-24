// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// PLATFORM-SPECIFIC: the program is compared with kotlinc's class bytes, which only the JVM
// backend writes.
// A read of a library property whose getter is composable is a call of the getter, so it takes the
// caller's composer and `$changed` as a call of a composable function does.
// FILE: screen.kt
package app

import androidx.compose.runtime.Composable
import androidx.compose.runtime.currentCompositeKeyHash

val log = StringBuilder()

@Composable
fun Screen(name: String) {
    log.append(name)
    val hash = currentCompositeKeyHash
    log.append(hash)
}

// FILE: box.kt
package app

import androidx.compose.runtime.Composer
import androidx.compose.runtime.ScopeUpdateScope
import java.lang.reflect.InvocationHandler
import java.lang.reflect.Proxy

fun <T> implement(type: Class<T>, handler: InvocationHandler): T =
    type.cast(Proxy.newProxyInstance(type.classLoader, arrayOf(type), handler))

fun box(): String {
    val scope = implement(ScopeUpdateScope::class.java) { _, _, _ -> null }
    val composer = implement(Composer::class.java) { proxy, method, args ->
        val name: String = method.name
        when (name) {
            "startRestartGroup" -> proxy
            "endRestartGroup" -> scope
            "sourceInformation", "sourceInformationMarkerStart", "sourceInformationMarkerEnd" -> null
            "changed" -> true
            "getSkipping" -> false
            "shouldExecute" -> true
            "getCompoundKeyHash" -> 42
            else -> throw IllegalStateException(name)
        }
    }
    Class.forName("app.ScreenKt")
        .getMethod("Screen", String::class.java, Composer::class.java, Integer.TYPE)
        .invoke(null, "n", composer, 0)
    val expected = "n42"
    return if (log.toString() == expected) "OK" else log.toString()
}

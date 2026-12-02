// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A default argument computed from another parameter is not static: the group evaluates it in a
// defaults group, which a recomposition that keeps the defaults skips, and the parameter's state
// is decided at run time. An object default is static, beside a computed one.
// PLATFORM-SPECIFIC: JVM bytes are compared with kotlinc's, and a `java.lang.reflect.Proxy`
// composer observes the group.
// FILE: computedDefaults.kt
package screens

import androidx.compose.runtime.Composable

@Composable
fun Show(text: String, size: Int) {
    println(text + size)
}

@Composable
fun Screen(label: String, count: Int = label.length) {
    Show(label, count)
}

@Composable
fun Mixed(label: String, tag: String = "x", count: Int = label.length + 1) {
    Show(label + tag, count)
}

object Marker

@Composable
fun Both(label: String, marker: Marker = Marker, count: Int = label.length) {
    Show(label, count)
}

// What a default reads counts as read, whether or not the body reads anything.
@Composable
fun Unused(label: String, count: Int = label.length) {
}

@Composable
fun Tail(label: String, count: Int = label.length) {
    Show("", count)
}

// FILE: box.kt
package screens

import androidx.compose.runtime.Composer
import androidx.compose.runtime.ScopeUpdateScope
import java.lang.reflect.InvocationHandler
import java.lang.reflect.Proxy

fun <T> implement(type: Class<T>, handler: InvocationHandler): T =
    type.cast(Proxy.newProxyInstance(type.classLoader, arrayOf(type), handler))

fun box(): String {
    val log = StringBuilder()
    var invalid = true
    val scope = implement(ScopeUpdateScope::class.java) { _, _, _ -> null }
    val composer = implement(Composer::class.java) { proxy, method, args ->
        val name: String = method.name
        when (name) {
            "startRestartGroup" -> {
                log.append("start;")
                proxy
            }
            "sourceInformation" -> null
            "changed" -> true
            "shouldExecute" -> true
            "startDefaults" -> {
                log.append("defaults;")
                null
            }
            "getDefaultsInvalid" -> invalid
            "endDefaults" -> {
                log.append("enddefaults;")
                null
            }
            "skipToGroupEnd" -> {
                log.append("skip;")
                null
            }
            "endRestartGroup" -> {
                log.append("end;")
                scope
            }
            else -> throw IllegalStateException(name)
        }
    }
    val screen = Class.forName("screens.ComputedDefaultsKt").getMethod(
        "Screen",
        String::class.java,
        Integer.TYPE,
        Composer::class.java,
        Integer.TYPE,
        Integer.TYPE,
    )
    // `Screen("a")`, its `count` omitted, the defaults not invalid and a forced recomposition.
    invalid = false
    screen.invoke(null, "a", 0, composer, 1, 2)
    if (log.toString() != "start;defaults;skip;enddefaults;start;end;end;") return log.toString()
    log.setLength(0)
    invalid = true
    screen.invoke(null, "a", 0, composer, 0, 2)
    if (log.toString() != "start;defaults;enddefaults;start;end;end;") return log.toString()
    return "OK"
}

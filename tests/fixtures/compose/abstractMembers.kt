// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A composable member an interface declares has no body to group: only its signature takes the
// composer and the `$changed` bits, and a class that overrides it is transformed like any other
// member.
// PLATFORM-SPECIFIC: JVM bytes are compared with kotlinc's, and a `java.lang.reflect.Proxy`
// composer observes the group.
// FILE: abstractMembers.kt
package screens

import androidx.compose.runtime.Composable

interface Renderer {
    @Composable
    fun Render(text: String)

    @Composable
    fun Count(): Int
}

class Printer : Renderer {
    @Composable
    override fun Render(text: String) {
        println(text)
    }

    @Composable
    override fun Count(): Int = 3
}

abstract class Screen {
    @Composable
    abstract fun Content(label: String, count: Int)
}

class Home : Screen() {
    @Composable
    override fun Content(label: String, count: Int) {
        println(label + count)
    }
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
    val scope = implement(ScopeUpdateScope::class.java) { _, _, _ -> null }
    val composer = implement(Composer::class.java) { proxy, method, _ ->
        val name: String = method.name
        when (name) {
            "startRestartGroup" -> {
                log.append("start;")
                proxy
            }
            "sourceInformation", "sourceInformationMarkerStart", "sourceInformationMarkerEnd",
            "startReplaceGroup", "endReplaceGroup" -> null
            "changed" -> true
            "getSkipping" -> false
            "shouldExecute" -> true
            "endRestartGroup" -> {
                log.append("end;")
                scope
            }
            else -> throw IllegalStateException(name)
        }
    }
    val renderer: Renderer = Printer()
    val int = Integer.TYPE
    val render = Renderer::class.java.getMethod("Render", String::class.java, Composer::class.java, int)
    render.invoke(renderer, "x", composer, 0)
    val count = Renderer::class.java.getMethod("Count", Composer::class.java, int).invoke(renderer, composer, 0)
    if (count != 3) return "Count: $count"
    if (log.toString() != "start;end;") return log.toString()
    return "OK"
}

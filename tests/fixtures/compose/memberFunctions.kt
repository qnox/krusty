// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// A composable member function is a restartable, skippable group like a top-level one; its
// dispatch receiver is the `$this` the group compares, and the `$changed` bits of its value
// parameters follow it.
// PLATFORM-SPECIFIC: JVM bytes are compared with kotlinc's, and a `java.lang.reflect.Proxy`
// composer observes the group.
// FILE: memberFunctions.kt
package screens

import androidx.compose.runtime.Composable

@Composable
fun Leaf(text: String) {
    println(text)
}

class Holder {
    @Composable
    fun Render(text: String) {
        Leaf(text)
    }

    @Composable
    fun Twice() {
        Render("a")
        Render("b")
    }
}

// The receiver is tracked only when the body reads it, after the declared values; a class with a
// mutable field is unstable, so its members never skip. A member's default argument is assigned
// by its own group, and a call that omits it passes the mask.
class Counter(var count: Int) {
    @Composable
    fun Show(label: String) {
        Leaf(label + count)
    }

    @Composable
    fun Defaulted(label: String, suffix: String = "!", size: Int = 2) {
        Leaf(label + suffix + size)
    }

    @Composable
    fun Callers(label: String) {
        Defaulted(label)
        Defaulted(label, "?", 5)
        Show(label)
    }
}

class Label(val text: String) {
    @Composable
    fun Read(): String = text
}

@Composable
fun ShowLocal() {
    val label = Label("local")
    val first = label.Read()
    val second = Label("direct").Read()
    Leaf(first + second)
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
            "sourceInformation" -> null
            "changed" -> true
            "shouldExecute" -> true
            "endRestartGroup" -> {
                log.append("end;")
                scope
            }
            else -> throw IllegalStateException(name)
        }
    }
    Holder::class.java.getMethod("Twice", Composer::class.java, Integer.TYPE)
        .invoke(Holder(), composer, 0)
    if (log.toString() != "start;start;start;end;end;start;start;end;end;end;") return log.toString()
    log.setLength(0)
    Class.forName("screens.MemberFunctionsKt")
        .getMethod("ShowLocal", Composer::class.java, Integer.TYPE)
        .invoke(null, composer, 0)
    if (log.toString() != "start;start;end;end;") return log.toString()
    return "OK"
}

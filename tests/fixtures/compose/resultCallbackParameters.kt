// TARGET_BACKEND: JVM
// WITH_STDLIB
// WITH_COMPOSE
// FILE: callbacks.kt
package screens

import androidx.compose.runtime.Composable

@Composable
fun Evaluate(block: @Composable () -> String): String = block()

@Composable
fun Decorate(prefix: String, block: @Composable (Int) -> String): String {
    return prefix + block(7)
}

// FILE: box.kt
package screens

import androidx.compose.runtime.Composer
import java.lang.reflect.Proxy

fun box(): String {
    val log = StringBuilder()
    val composer = Composer::class.java.cast(
        Proxy.newProxyInstance(Composer::class.java.classLoader, arrayOf(Composer::class.java)) { _, method, _ ->
            when (method.name) {
                "sourceInformationMarkerStart" -> log.append("start;")
                "sourceInformationMarkerEnd" -> log.append("end;")
                else -> throw IllegalStateException(method.name)
            }
            null
        }
    )
    val facade = Class.forName("screens.CallbacksKt")
    val evaluate = facade.getMethod("Evaluate", Function2::class.java, Composer::class.java, Integer.TYPE)
    val decorate = facade.getMethod("Decorate", String::class.java, Function3::class.java, Composer::class.java, Integer.TYPE)
    val first: (Composer, Int) -> String = { actual, changed ->
        check(actual === composer)
        log.append("first($changed);")
        "first"
    }
    val second: (Int, Composer, Int) -> String = { value, actual, changed ->
        check(actual === composer)
        log.append("second($value,$changed);")
        "second"
    }
    if (evaluate.invoke(null, first, composer, 4) != "first") return "Evaluate"
    if (decorate.invoke(null, "prefix:", second, composer, 32) != "prefix:second") return "Decorate"
    val expected = "start;first(4);end;start;second(7,38);end;"
    return if (log.toString() == expected) "OK" else log.toString()
}

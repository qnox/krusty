// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: `java.util.function.Consumer` is a JDK class.

import java.util.function.Consumer

fun box(): String {
    var seen = ""
    val consumer: Consumer<String?> = Consumer { value: String ->
        seen = value
    }
    consumer.accept("OK")
    return seen
}

// TARGET_BACKEND: JVM_IR, WASM_JS

import kotlin.random.Random

fun box(): String {
    val result = Random.nextInt(20)
    return if (result in 0 until 20) "OK" else "unexpected: $result"
}

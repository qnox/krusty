import kotlin.random.Random

fun box(): String {
    val result = Random.nextInt(20)
    if (result !in 0 until 20) return "unexpected: $result"
    // The default Random draws both boolean values once its file initialization has run, on every
    // target (the Wasm JS target seeds it through a `js(...)` host call).
    var seenTrue = false
    var seenFalse = false
    repeat(64) {
        if (Random.nextBoolean()) seenTrue = true else seenFalse = true
    }
    return if (seenTrue && seenFalse) "OK" else "the default Random drew a single boolean value"
}

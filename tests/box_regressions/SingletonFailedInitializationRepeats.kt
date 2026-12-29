// FIX_KOTLINC_DEFECTS: WasmPublishesObjectWhoseInitializerFailed
object Broken {
    val value: Int = error("boom")
}

fun box(): String {
    var failures = 0
    repeat(3) {
        try { Broken.value } catch (e: Throwable) { failures++ }
    }
    return if (failures == 3) "OK" else "fail: $failures"
}

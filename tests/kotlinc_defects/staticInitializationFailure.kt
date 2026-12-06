// LANGUAGE: +CompanionBlocksAndExtensions
class Holder {
    companion {
        val value: String = run { throw IllegalStateException("boom") }
    }
}

fun box(): String {
    var first = "none"
    var second = "none"
    try {
        Holder.value
    } catch (e: Throwable) {
        first = e::class.simpleName + ":" + e.cause?.message
    }
    try {
        Holder.value
    } catch (e: Throwable) {
        second = e::class.simpleName + ":" + e.message
    }
    return "$first|$second"
}

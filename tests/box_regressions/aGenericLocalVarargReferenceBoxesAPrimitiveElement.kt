
fun box(): String {
    var status = "FAIL"
    fun <F> localFunction(vararg flags: F) {
        status = if (flags[0]!!.equals(true)) "OK" else "FAIL"
    }
    val update: (Boolean) -> Unit = ::localFunction
    update(true)
    return status
}

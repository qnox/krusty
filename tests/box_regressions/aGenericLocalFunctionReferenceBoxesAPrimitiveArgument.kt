
fun box(): String {
    var status = "FAIL"
    fun <F> localFunction(flag: F) {
        status = if (flag!!.equals(true)) "OK" else "FAIL"
    }
    val update: (Boolean) -> Unit = ::localFunction
    update(true)
    return status
}

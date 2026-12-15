interface PropApi {
    val tag: String get() = "interface"
    var count: Int
}

open class HiddenPropBase {
    private val tag: String = "private"
}

class PropDelegate : HiddenPropBase(), PropApi {
    override var count: Int = 1
}

class PropWrapper(d: PropDelegate) : PropApi by d

fun box(): String {
    val w = PropWrapper(PropDelegate())
    if (w.tag != "interface") return "fail-tag:${w.tag}"
    w.count = 5
    if (w.count != 5) return "fail-count:${w.count}"
    val api: PropApi = w
    if (api.tag != "interface") return "fail-api-tag:${api.tag}"
    return "OK"
}

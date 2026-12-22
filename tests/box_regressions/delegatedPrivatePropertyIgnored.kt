open class HiddenPropertyBase {
    private val label: String = "private"
    private var count: Int = 1
}

interface DelegatedPropertyApi {
    val label: String get() = "interface"
    var count: Int
}

class DelegatedPropertyImpl : HiddenPropertyBase(), DelegatedPropertyApi {
    override var count: Int = 2
}

class DelegatedPropertyWrapper(d: DelegatedPropertyImpl) : DelegatedPropertyApi by d
class DelegatedPropertySubWrapper(d: DelegatedPropertyImpl) : HiddenPropertyBase(), DelegatedPropertyApi by d

fun box(): String {
    val w = DelegatedPropertyWrapper(DelegatedPropertyImpl())
    if (w.label != "interface") return "fail w.label=${w.label}"
    if (w.count != 2) return "fail w.count=${w.count}"
    w.count = 5
    if (w.count != 5) return "fail w.count2=${w.count}"
    val wApi: DelegatedPropertyApi = w
    if (wApi.label != "interface") return "fail wApi.label=${wApi.label}"
    wApi.count = 7
    if (wApi.count != 7) return "fail wApi.count=${wApi.count}"

    val sw = DelegatedPropertySubWrapper(DelegatedPropertyImpl())
    if (sw.label != "interface") return "fail sw.label=${sw.label}"
    if (sw.count != 2) return "fail sw.count=${sw.count}"
    sw.count = 9
    if (sw.count != 9) return "fail sw.count2=${sw.count}"
    val swApi: DelegatedPropertyApi = sw
    if (swApi.label != "interface") return "fail swApi.label=${swApi.label}"
    swApi.count = 11
    if (swApi.count != 11) return "fail swApi.count=${swApi.count}"

    return "OK"
}

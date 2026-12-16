interface DelegatedApi {
    fun label(): String = "interface"
    fun compute(x: Int): String
}

open class HiddenBase {
    private fun label(): String = "private"
    private fun compute(x: Int): String = "private:$x"
}

class DelegateImpl : HiddenBase(), DelegatedApi {
    override fun compute(x: Int): String = "impl:$x"
}

class DelegatedWrapper(d: DelegateImpl) : DelegatedApi by d

fun box(): String {
    val wrapper = DelegatedWrapper(DelegateImpl())
    if (wrapper.label() != "interface") return "fail label: ${wrapper.label()}"
    if (wrapper.compute(7) != "impl:7") return "fail compute: ${wrapper.compute(7)}"
    val api: DelegatedApi = wrapper
    if (api.label() != "interface") return "fail api label: ${api.label()}"
    if (api.compute(9) != "impl:9") return "fail api compute: ${api.compute(9)}"
    return "OK"
}

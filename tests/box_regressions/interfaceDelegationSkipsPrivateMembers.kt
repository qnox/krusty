interface Api {
    val tag: String

    fun summary(): String =
        privHelper() + "|" + privProp + "|" + tag.privExt() + "|" + tag.privExtProp

    private fun privHelper(): String = "Api.fn:$tag"
    private val privProp: String
        get() = "Api.prop:$tag"

    private fun String.privExt(): String = "Api.ext:$this"
    private val String.privExtProp: String
        get() = "Api.extProp:$this"

    fun format(x: String): String = format(x.length)
    private fun format(x: Int): String = "Api.len:$x"
}

interface SubApi : Api {
    fun subSummary(): String = subPriv() + "|" + summary()
    private fun subPriv(): String = "Sub.fn:$tag"
}

open class Impl(override val tag: String) : SubApi {
    private fun privHelper(): String = "Impl.fn"
    private val privProp: String
        get() = "Impl.prop"
}

class DelegDirect(val d: Api) : Api by d {
    private fun privHelper(): String = "Direct.fn"
    private val privProp: String
        get() = "Direct.prop"

    fun own(): String = privHelper() + "|" + privProp
}

class DelegImpl : Api by Impl("impl") {
    private fun privHelper(): String = "DelegImpl.fn"
    private val privProp: String
        get() = "DelegImpl.prop"

    fun own(): String = privHelper() + "|" + privProp
}

class DelegSubDirect(val s: SubApi) : SubApi by s

class DelegSubImpl : SubApi by Impl("sub")

fun box(): String {
    val direct = DelegDirect(Impl("d"))
    val expectedDirect = "Api.fn:d|Api.prop:d|Api.ext:d|Api.extProp:d"
    if (direct.summary() != expectedDirect) return "fail direct.summary: ${direct.summary()}"
    if (direct.format("abcd") != "Api.len:4") return "fail direct.format: ${direct.format("abcd")}"
    if (direct.own() != "Direct.fn|Direct.prop") return "fail direct.own: ${direct.own()}"
    val apiDirect: Api = direct
    if (apiDirect.summary() != expectedDirect) return "fail apiDirect.summary: ${apiDirect.summary()}"

    val impl = DelegImpl()
    val expectedImpl = "Api.fn:impl|Api.prop:impl|Api.ext:impl|Api.extProp:impl"
    if (impl.summary() != expectedImpl) return "fail impl.summary: ${impl.summary()}"
    if (impl.format("ab") != "Api.len:2") return "fail impl.format: ${impl.format("ab")}"
    if (impl.own() != "DelegImpl.fn|DelegImpl.prop") return "fail impl.own: ${impl.own()}"
    val apiImpl: Api = impl
    if (apiImpl.summary() != expectedImpl) return "fail apiImpl.summary: ${apiImpl.summary()}"

    val subDirect = DelegSubDirect(Impl("sd"))
    val expectedSubDirect = "Sub.fn:sd|Api.fn:sd|Api.prop:sd|Api.ext:sd|Api.extProp:sd"
    if (subDirect.subSummary() != expectedSubDirect) {
        return "fail subDirect.subSummary: ${subDirect.subSummary()}"
    }

    val subImpl = DelegSubImpl()
    val expectedSubImpl = "Sub.fn:sub|Api.fn:sub|Api.prop:sub|Api.ext:sub|Api.extProp:sub"
    if (subImpl.subSummary() != expectedSubImpl) {
        return "fail subImpl.subSummary: ${subImpl.subSummary()}"
    }

    return "OK"
}

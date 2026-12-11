// TARGET_BACKEND: JVM_IR
// FULL_JDK
// PLATFORM-SPECIFIC: `@JvmField` on an interface companion and Java reflection `Field.genericType` are JVM-specific.
// WITH_STDLIB
import java.lang.reflect.ParameterizedType

class ExtensionPoint<T>(val item: T)

interface Host {
    fun label(): String

    companion object {
        @JvmField
        val EP_NAME: ExtensionPoint<Host> = ExtensionPoint(object : Host {
            override fun label(): String = "host"
        })

        @JvmField
        val TAGS: List<String> = listOf("a", "b")
    }
}

interface GenericHost<T> {
    companion object {
        @JvmField
        val NAMES: List<String> = listOf("ok")
    }
}

fun box(): String {
    val epType = Host::class.java.getField("EP_NAME").genericType as? ParameterizedType
        ?: return "Fail: EP_NAME missing generic Signature"
    if (epType.rawType != ExtensionPoint::class.java) return "Fail rawType: ${epType.rawType}"
    val epArgs = epType.actualTypeArguments
    if (epArgs.size != 1 || epArgs[0] != Host::class.java) return "Fail EP_NAME arg"

    val tagsType = Host::class.java.getField("TAGS").genericType as? ParameterizedType
        ?: return "Fail: TAGS missing generic Signature"
    val tagsArgs = tagsType.actualTypeArguments
    if (tagsArgs.size != 1 || tagsArgs[0] != String::class.java) return "Fail TAGS arg"

    val namesType = GenericHost::class.java.getField("NAMES").genericType as? ParameterizedType
        ?: return "Fail: NAMES missing generic Signature"
    val namesArgs = namesType.actualTypeArguments
    if (namesArgs.size != 1 || namesArgs[0] != String::class.java) return "Fail NAMES arg"

    if (Host.EP_NAME.item.label() != "host") return "Fail value"
    if (Host.TAGS != listOf("a", "b")) return "Fail tags"
    if (GenericHost.NAMES != listOf("ok")) return "Fail names"
    return "OK"
}

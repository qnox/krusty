// MODULE: lib
// FILE: Lib.kt
package regexlowering

interface Tag<T> {
    fun tag(): T
}

interface Marker : Tag<String>

open class Base(val prefix: String, val factor: Int = 7) : Tag<String> {
    override fun tag(): String = "$prefix:$factor"
}

open class DefaultOnly(val scale: Int = 5) {
    open fun readScale(): Int = scale
}

fun buildDiamondAndSuperDefaults(prefix: String, tail: String?): String {
    val withPrefix = object : Base(prefix), Marker {
        override fun tag(): String = "${super<Base>.tag()}|${tail!!}"
    }
    val allDefaulted = object : DefaultOnly() {
        override fun readScale(): Int = super.readScale() + 2
    }
    val viaMarker: Marker = withPrefix
    val viaTag: Tag<String> = withPrefix
    val checked: CharSequence = tail!!
    return "${withPrefix.tag()}=${viaMarker.tag()}=${viaTag.tag()}=${allDefaulted.readScale()}=$checked"
}

// MODULE: main(lib)
// FILE: Main.kt
import regexlowering.buildDiamondAndSuperDefaults

fun box(): String {
    val result = buildDiamondAndSuperDefaults("p", "ok")
    if (result != "p:7|ok=p:7|ok=p:7|ok=7=ok") return "fail: $result"
    return "OK"
}

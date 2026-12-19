// MODULE: dep
package fixture

import kotlin.reflect.KProperty

class ProvidedReadOnly<T>(private val value: T) {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): T = value
}

class ProvidedReadWrite<T>(
    private val tag: String,
    private val owner: MutableRegistry,
) {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): T {
        val current = owner.stored
        val result = if (current == "") tag else current
        @Suppress("UNCHECKED_CAST")
        return result as T
    }

    operator fun setValue(thisRef: Any?, property: KProperty<*>, value: T) {
        owner.stored = "$tag:$value"
    }
}

class Marker(val label: String)

class Registry {
    var log: String = ""
    val probeS: Any = ""
    val probeM: Any = Marker("m")

    fun record(entry: String) {
        log = if (log == "") entry else "$log,$entry"
    }

    inline operator fun <reified T : Any> provideDelegate(
        thisRef: Any?,
        prop: KProperty<*>,
    ): ProvidedReadOnly<T> {
        @Suppress("UNCHECKED_CAST")
        return when {
            probeS is T -> {
                record("${prop.name}:String")
                ProvidedReadOnly("str:${prop.name}" as T)
            }
            probeM is T -> {
                record("${prop.name}:Marker")
                ProvidedReadOnly(Marker("marker:${prop.name}") as T)
            }
            else -> {
                record("${prop.name}:Other")
                ProvidedReadOnly("other" as T)
            }
        }
    }
}

class MutableRegistry {
    var stored: String = ""
    val probeS: Any = ""

    inline operator fun <reified T : Any> provideDelegate(
        thisRef: Any?,
        prop: KProperty<*>,
    ): ProvidedReadWrite<T> {
        val tag = if (probeS is T) "String" else "Other"
        return ProvidedReadWrite(tag, this)
    }
}

class GenericBox<T>(val tag: String)

class GenericProvider {
    var names: String = ""

    operator fun <T : Any> provideDelegate(
        thisRef: Any?,
        prop: KProperty<*>,
    ): ProvidedReadOnly<GenericBox<T>> {
        names = if (names == "") prop.name else "$names,${prop.name}"
        return ProvidedReadOnly(GenericBox(prop.name))
    }
}

class ExtRegistry {
    var log: String = ""
    val probeS: Any = ""
    val probeM: Any = Marker("m")

    fun record(entry: String) {
        log = if (log == "") entry else "$log,$entry"
    }
}

inline operator fun <reified T : Any> ExtRegistry.provideDelegate(
    thisRef: Any?,
    prop: KProperty<*>,
): ProvidedReadOnly<T> {
    @Suppress("UNCHECKED_CAST")
    return when {
        probeS is T -> {
            record("ext:${prop.name}:String")
            ProvidedReadOnly("ext:${prop.name}" as T)
        }
        probeM is T -> {
            record("ext:${prop.name}:Marker")
            ProvidedReadOnly(Marker("ext:${prop.name}") as T)
        }
        else -> {
            record("ext:${prop.name}:Other")
            ProvidedReadOnly("other" as T)
        }
    }
}

// MODULE: main(dep)
package fixture

import kotlin.properties.ReadOnlyProperty
import kotlin.reflect.KProperty

class LocalRegistry {
    var log: String = ""
    val probeS: Any = ""
    val probeM: Any = Marker("m")

    fun record(entry: String) {
        log = if (log == "") entry else "$log,$entry"
    }

    inline operator fun <reified T : Any> provideDelegate(
        thisRef: Any?,
        prop: KProperty<*>,
    ): ProvidedReadOnly<T> {
        @Suppress("UNCHECKED_CAST")
        return when {
            probeS is T -> {
                record("local:${prop.name}:String")
                ProvidedReadOnly("local:${prop.name}" as T)
            }
            probeM is T -> {
                record("local:${prop.name}:Marker")
                ProvidedReadOnly(Marker("local:${prop.name}") as T)
            }
            else -> {
                record("local:${prop.name}:Other")
                ProvidedReadOnly("other" as T)
            }
        }
    }
}

private val topReg = Registry()
val topStr: String by topReg
val topMarker: Marker by topReg

private val localTopReg = LocalRegistry()
val localTopStr: String by localTopReg

class Holder(private val reg: Registry, private val localReg: LocalRegistry) {
    val memberStr: String by reg
    val localMemberStr: String by localReg
}

private inline fun <reified U : Any> fetchDifferentName(reg: Registry): U {
    val propU: U by reg
    return propU
}

private inline fun <reified T : Any> fetchSameName(reg: Registry): T {
    val propT: T by reg
    return propT
}

private inline fun <reified T : Any> fetchSameNameLocal(reg: LocalRegistry): T {
    val propLocalT: T by reg
    return propLocalT
}

fun box(): String {
    val reg = Registry()
    val localS: String by reg
    val localM: Marker by reg
    if (localS != "str:localS") return "fail localS: $localS"
    if (localM.label != "marker:localM") return "fail localM: ${localM.label}"

    val localReg = LocalRegistry()
    val holder = Holder(reg, localReg)
    if (holder.memberStr != "str:memberStr") return "fail memberStr: ${holder.memberStr}"
    if (holder.localMemberStr != "local:localMemberStr") return "fail localMemberStr: ${holder.localMemberStr}"
    if (topStr != "str:topStr") return "fail topStr: $topStr"
    if (topMarker.label != "marker:topMarker") return "fail topMarker: ${topMarker.label}"
    if (localTopStr != "local:localTopStr") return "fail localTopStr: $localTopStr"

    val diffS: String = fetchDifferentName(reg)
    val diffM: Marker = fetchDifferentName(reg)
    if (diffS != "str:propU" || diffM.label != "marker:propU") return "fail diff: $diffS ${diffM.label}"

    val sameS: String = fetchSameName(reg)
    val sameM: Marker = fetchSameName(reg)
    if (sameS != "str:propT" || sameM.label != "marker:propT") return "fail same: $sameS ${sameM.label}"

    val mutReg = MutableRegistry()
    var mutableS: String by mutReg
    if (mutableS != "String") return "fail mut initial: $mutableS"
    mutableS = "hi"
    if (mutableS != "String:hi") return "fail mut updated: $mutableS"

    val genericProvider = GenericProvider()
    val items: GenericBox<String> by genericProvider
    if (items.tag != "items" || genericProvider.names != "items") return "fail generic"

    val extReg = ExtRegistry()
    val extS: String by extReg
    val extM: Marker by extReg
    if (extS != "ext:extS" || extM.label != "ext:extM") return "fail ext: $extS ${extM.label}"

    val sameLocalS: String = fetchSameNameLocal(localReg)
    if (sameLocalS != "local:propLocalT") return "fail sameLocal: $sameLocalS"

    val expectedRegLog = "localS:String,localM:Marker,memberStr:String,propU:String,propU:Marker,propT:String,propT:Marker"
    if (reg.log != expectedRegLog) return "fail reg.log: ${reg.log}"
    if (topReg.log != "topStr:String,topMarker:Marker") return "fail topReg.log: ${topReg.log}"
    if (localTopReg.log != "local:localTopStr:String") return "fail localTopReg.log: ${localTopReg.log}"
    if (extReg.log != "ext:extS:String,ext:extM:Marker") return "fail extReg.log: ${extReg.log}"
    if (localReg.log != "local:localMemberStr:String,local:propLocalT:String") return "fail localReg.log: ${localReg.log}"

    return "OK"
}

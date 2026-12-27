// WITH_STDLIB
// WITH_SERIALIZATION
import kotlinx.serialization.*
import kotlinx.serialization.builtins.serializer

@Serializable
class Contextually(
    @Contextual val plain: () -> Int,
    @Contextual val nullable: ((Int) -> String)? = null,
    @Contextual val suspending: (suspend Int.(String) -> Unit)? = null,
    @Contextual val mixed: ((List<Int>) -> Long?)? = null,
)

@Serializable
class Polymorph(
    @Polymorphic val plain: () -> Int,
    @Polymorphic val nullable: ((Int) -> String)? = null,
)

@Serializable
class Generic<T>(@Contextual val sink: (T) -> Unit)

@Serializable
class UnitProperties(val one: Unit, val many: List<Unit>, val maybe: Unit? = null)

fun box(): String {
    val contextual = Contextually.serializer().descriptor
    for (i in 0 until contextual.elementsCount) {
        val kind = contextual.getElementDescriptor(i).kind.toString()
        if (kind != "CONTEXTUAL") return "contextual $i $kind"
    }
    val polymorph = Polymorph.serializer().descriptor
    for (i in 0 until polymorph.elementsCount) {
        val kind = polymorph.getElementDescriptor(i).kind.toString()
        if (kind != "OPEN") return "polymorphic $i $kind"
    }
    val generic = Generic.serializer(String.serializer()).descriptor
    val sink = generic.getElementDescriptor(0).kind.toString()
    if (sink != "CONTEXTUAL") return "generic $sink"
    val units = UnitProperties.serializer().descriptor
    val unit = units.getElementDescriptor(0).serialName
    if (unit != "kotlin.Unit") return "unit $unit"
    return "OK"
}

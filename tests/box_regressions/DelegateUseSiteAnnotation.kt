// TARGET_BACKEND: JVM_IR
// PLATFORM-SPECIFIC: the program reads the annotation reflectively from the class-file field.
// A `@delegate:` annotation lands on the field that holds a delegated property's delegate.
import kotlin.reflect.KProperty

@Retention(AnnotationRetention.RUNTIME)
@Target(AnnotationTarget.FIELD)
annotation class OnField(val name: String)

class Holder {
    @delegate:OnField("size")
    val size: Int by lazy { 6 }

    @delegate:OnField("label")
    @get:Deprecated("hidden")
    val label: String by Fixed("label")
}

@delegate:OnField("top")
val top: Int by lazy { 7 }

class Fixed(private val value: String) {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): String = value
}

fun box(): String {
    val holder = Holder()
    if (top != 7) return "top $top"
    if (holder.size != 6) return "size ${holder.size}"
    val fields = Holder::class.java.declaredFields.sortedBy { it.name }
    val names = fields.map { field ->
        field.name + "=" + (field.getAnnotation(OnField::class.java)?.name ?: "none")
    }
    if (names != listOf("label\$delegate=label", "size\$delegate=size")) return names.toString()
    return "OK"
}

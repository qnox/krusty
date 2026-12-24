// A library body reads the property of an annotation class instance, as the kotlinx.serialization
// JSON encoder reads `JsonClassDiscriminator.discriminator` off a descriptor's annotation. The
// body is lowered whether or not its annotation branch runs.
// MODULE: lib
annotation class Tag(val name: String)

fun tagName(annotation: Any): String = if (annotation is Tag) annotation.name else "OK"

// MODULE: main(lib)
fun box(): String = tagName("not a tag")

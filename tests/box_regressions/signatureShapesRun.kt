class Tag<T>(val label: T)
OPTIONAL_JVM_INLINE_ANNOTATION value class Slot(val tag: Tag<String>)
class Holder(val tags: Array<Tag<String>>, val plain: Array<String>)
fun <T> apply(tag: Tag<T>, step: (Tag<T>) -> Tag<T>): Tag<T> = step(tag)
fun box(): String {
val tag = apply(Tag("OK")) { seen: Tag<String> -> seen }
val holder = Holder(arrayOf(tag), arrayOf("x"))
return Slot(holder.tags[0]).tag.label
}

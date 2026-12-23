OPTIONAL_JVM_INLINE_ANNOTATION
value class Wrap(val s: String)
interface Base { fun get(): Wrap }
class Impl(val w: Wrap) : Base { override fun get(): Wrap = w }
fun box(): String {
val base: Base = Impl(Wrap("OK"))
return base.get().s
}

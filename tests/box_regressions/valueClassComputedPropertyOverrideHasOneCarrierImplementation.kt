interface Base { val id: Int }
OPTIONAL_JVM_INLINE_ANNOTATION
value class Child(val stored: Int) : Base {
override val id: Int get() = stored
}
fun box(): String {
val base: Base = Child(5)
return if (base.id == 5) "OK" else "Fail"
}

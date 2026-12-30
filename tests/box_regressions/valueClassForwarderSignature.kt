// A forwarder for an inherited default member in a value class, or one taking a value class, signs
// the type the class applies, expanded with its arguments.

interface IFoo<T> {
    fun own(value: T): T = value
    fun self(): T? = null
}

OPTIONAL_JVM_INLINE_ANNOTATION
value class Plain(val x: Int) : IFoo<Plain>

OPTIONAL_JVM_INLINE_ANNOTATION
value class Text<T : String>(val x: T) : IFoo<Text<String>>

OPTIONAL_JVM_INLINE_ANNOTATION
value class Items<E>(val x: List<E>) : IFoo<Items<String>>

OPTIONAL_JVM_INLINE_ANNOTATION
value class Boxed(val x: Int) : IFoo<Boxed?>

class Holder : IFoo<Items<Int>>

class Plainly : IFoo<Text<String>>

fun box(): String = if (Text("OK").own(Text("OK")) == Text("OK")) "OK" else "fail"

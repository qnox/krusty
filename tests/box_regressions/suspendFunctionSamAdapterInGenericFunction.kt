// WITH_STDLIB
fun interface Foo<P> : suspend (P) -> Unit
fun interface Foo2<P> : suspend (P) -> Unit

class Bar<P>(val foo: Foo<P>)

fun <P> create(foo: Foo2<P>): Bar<P> = Bar(foo)

fun box(): String {
    val bar = create<Int> {}
    return if (bar.foo != null) "OK" else "fail"
}

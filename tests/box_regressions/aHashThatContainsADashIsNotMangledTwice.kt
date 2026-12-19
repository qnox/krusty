// A mangle suffix is `-` plus seven base64url characters, and those characters include `-`
// (`memberFun--ndakOA`). A call through an interface must keep the declaration's single suffix.

OPTIONAL_JVM_INLINE_ANNOTATION value class S(val x: String)
interface IFoo { fun memberFun(s1: S, s2: String): String }
object FooImpl : IFoo { override fun memberFun(s1: S, s2: String): String = s1.x + s2 }
fun box(): String {
    val foo: IFoo = FooImpl
    return foo.memberFun(S("O"), "K")
}

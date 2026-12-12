// A dependency interface member's compile-only annotation whose class is not on the consumer
// module's classpath is omitted from the generated delegation forwarder while annotations
// present on the classpath are still copied.
// MODULE: compileOnly
@Target(AnnotationTarget.FUNCTION)
@Retention(AnnotationRetention.RUNTIME)
annotation class CompileOnlyMark

// MODULE: present
@Target(AnnotationTarget.FUNCTION)
@Retention(AnnotationRetention.RUNTIME)
annotation class PresentMark

// MODULE: lib(compileOnly, present)
interface Service {
    @CompileOnlyMark
    @PresentMark
    fun work(input: String): String
}
class ServiceImpl : Service {
    override fun work(input: String): String = input
}

// MODULE: main(lib, present)
class Delegating(delegate: Service = ServiceImpl()) : Service by delegate
fun box(): String = Delegating().work("OK")

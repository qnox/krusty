// LANGUAGE: +MultiPlatformProjects
// app-platform redeclares the classes of lib-common, which lib-common's own code and app-common's
// code build, read and test instances of. kotlinc links one declaration per signature and the
// program's own module wins every signature it declares, so all of that code reaches
// app-platform's classes.

// MODULE: lib-common
class Some(val origin: String = "common")

object Single {
    fun origin(): String = "common"
}

fun libTypeTest(value: Any): Boolean = value is Some

fun libObjectRead(): String = Single.origin()

fun libConstructedOrigin(): String = Some().origin

// MODULE: lib-platform()()(lib-common)

// MODULE: app-common(lib-common)
fun accept(s: Some) {}

fun commonTypeTest(value: Any): Boolean = value is Some

fun commonObjectRead(): String = Single.origin()

fun commonConstruct(): Any = Some()

fun commonConstructedOrigin(): String = Some().origin

// MODULE: app-platform(lib-platform)()(app-common)
class Some(val origin: String = "platform")

object Single {
    fun origin(): String = "platform"
}

fun box(): String {
    val some: Any = Some()
    if (some !is Some) return "type test"
    if (Single.origin() != "platform") return "object"
    if (Some().origin != "platform") return "constructor"
    accept(Some())
    if (!commonTypeTest(some)) return "common type test"
    if (commonObjectRead() != "platform") return "common object read: ${commonObjectRead()}"
    if (commonConstruct() !is Some) return "common construction is not the platform class"
    if (commonConstructedOrigin() != "platform") return "common construct: ${commonConstructedOrigin()}"
    if (!libTypeTest(some)) return "library type test"
    if (libObjectRead() != "platform") return "library object read: ${libObjectRead()}"
    if (libConstructedOrigin() != "platform") return "library construct: ${libConstructedOrigin()}"
    return "OK"
}

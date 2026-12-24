// LANGUAGE: +MultiPlatformProjects
// A class of a common fragment extends an `expect` class that an `actual typealias` actualizes with
// a library class whose own base is a runtime class: its message reaches the runtime's throwable
// through the dependency's constructor, not the `expect` declaration's.

// MODULE: lib-common

// MODULE: lib-inter()()(lib-common)
open class InterException(message: String?) : Exception(message)

// MODULE: lib-platform()()(lib-inter)

// MODULE: app-common(lib-common)
expect open class CommonException(message: String?) : Exception

class CommonExceptionInheritor(message: String?) : CommonException(message)

// MODULE: app-inter(lib-inter)()(app-common)
actual typealias CommonException = InterException

// MODULE: app-platform(lib-platform)()(app-inter)
fun box(): String {
    val failure: Throwable = CommonExceptionInheritor("OK")
    if (failure !is InterException) return "Fail type"
    return failure.message ?: "Fail message"
}

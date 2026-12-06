interface Context {
    val prefix: String
}

class Reporter

class Factory<A>(val name: String)

// kotlinc interns a context parameter's strings before the extension receiver's, so the string
// table of this declaration's metadata lists `Context` and `context` ahead of `Reporter`.
context(context: Context)
fun <A> Reporter.describe(factory: Factory<A>, a: A): String = "${context.prefix}${factory.name}:$a"

fun box(): String {
    val reporter = Reporter()
    val result = with(object : Context {
        override val prefix = "#"
    }) { reporter.describe(Factory<Int>("f"), 1) }
    return if (result == "#f:1") "OK" else result
}

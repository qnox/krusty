// MODULE: lib
interface Context {
    val prefix: String
}

class CheckerContext(override val prefix: String) : Context

class Reporter {
    val reports = mutableListOf<String>()
}

class Factory<A, B>(val name: String)

// The context parameter takes no argument at the call site, so the value arguments `a` and `b`
// bind `A` and `B` independently of the context parameter that precedes them.
context(context: Context)
fun <A, B> Reporter.reportOn(factory: Factory<A, B>, a: A, b: B) {
    reports += "${context.prefix}${factory.name}:$a:$b"
}

context(context: Context)
fun <A, B> Reporter.pair(a: A, b: B): String = "${context.prefix}$a/$b"

// MODULE: main(lib)
context(context: CheckerContext, reporter: Reporter)
fun check(): String {
    reporter.reportOn(Factory<String, Int>("f"), "a", 1)
    return reporter.pair("x", 2.5)
}

fun box(): String {
    val reporter = Reporter()
    val pair = with(CheckerContext("#")) { with(reporter) { check() } }
    if (pair != "#x/2.5") return "pair: $pair"
    if (reporter.reports != listOf("#f:a:1")) return "reports: ${reporter.reports}"
    return "OK"
}

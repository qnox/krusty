// WITH_STDLIB
// A local class named from an anonymous object nested inside another anonymous object: in the outer
// object's supertype-constructor argument (a lambda building the inner object), in a member body, and
// in a property initializer. Every nesting level sees the local classes the outermost one sees.

interface Parser<T> {
    fun parse(raw: String): T
}

class Context {
    val parsers = ArrayList<Parser<*>>()
    fun <T> add(parser: Parser<T>) {
        parsers.add(parser)
    }
}

fun build(block: Context.() -> Unit): Context = Context().also(block)

abstract class Base(val name: String, val context: Context)

fun box(): String {
    class Value(val v: Int)

    val outer = object : Base("n", build {
        add(object : Parser<Value> {
            override fun parse(raw: String): Value = Value(raw.toInt())
        })
    }) {
        fun member(): Parser<Value> = object : Parser<Value> {
            override fun parse(raw: String): Value = Value(raw.length)
        }

        val property: Parser<Value> = object : Parser<Value> {
            override fun parse(raw: String): Value = Value(-raw.toInt())
        }
    }

    @Suppress("UNCHECKED_CAST")
    val fromSuper = (outer.context.parsers[0] as Parser<Value>).parse("333").v
    if (fromSuper != 333) return "FAIL super argument: $fromSuper"
    val fromMember = outer.member().parse("abcd").v
    if (fromMember != 4) return "FAIL member: $fromMember"
    val fromProperty = outer.property.parse("5").v
    if (fromProperty != -5) return "FAIL property: $fromProperty"
    return "OK"
}

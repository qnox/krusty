// WITH_STDLIB
// kotlinc orders an anonymous object's enclosing instance among its captured locals by first use:
// the instance comes first only when the body reads it before any captured local.
open class Visitor {
    open fun visit() {}
}

class Host(val prefix: String) {
    fun format(value: String) = "$prefix#$value"

    fun localThenImplicit(): String {
        val out = StringBuilder()
        val visitor = object : Visitor() {
            override fun visit() { out.append(format("h")) }
        }
        visitor.visit()
        return out.toString()
    }

    fun localThenLabeled(): String {
        val out = StringBuilder()
        val visitor = object : Visitor() {
            override fun visit() { out.append(this@Host.prefix) }
        }
        visitor.visit()
        return out.toString()
    }

    fun labeledThenLocal(): String {
        val out = StringBuilder()
        val visitor = object : Visitor() {
            override fun visit() {
                val text = this@Host.format("q")
                out.append(text)
            }
        }
        visitor.visit()
        return out.toString()
    }

    fun implicitThenLocal(): String {
        val out = StringBuilder()
        val visitor = object : Visitor() {
            override fun visit() {
                val text = format("r")
                out.append(text)
            }
        }
        visitor.visit()
        return out.toString()
    }

    fun twoLocalsAroundTheInstance(): String {
        val first = StringBuilder()
        val second = StringBuilder()
        val visitor = object : Visitor() {
            override fun visit() {
                first.append("a")
                second.append(format("b"))
            }
        }
        visitor.visit()
        return first.append(second).toString()
    }
}

fun box(): String {
    val host = Host("p")
    if (host.localThenImplicit() != "p#h") return "FAIL localThenImplicit"
    if (host.localThenLabeled() != "p") return "FAIL localThenLabeled"
    if (host.labeledThenLocal() != "p#q") return "FAIL labeledThenLocal"
    if (host.implicitThenLocal() != "p#r") return "FAIL implicitThenLocal"
    if (host.twoLocalsAroundTheInstance() != "ap#b") return "FAIL twoLocalsAroundTheInstance"
    return "OK"
}

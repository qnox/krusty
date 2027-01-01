class Session(val tag: String) {
    fun analyze(name: String): String = "$tag:$name"
}

open class Visitor {
    open fun visit() {}
}

fun dispatchRef(fn: (String) -> Unit, value: String) {
    fn(value)
}

fun withSession(block: Session.() -> Unit) {
    Session("S").block()
}

// 1. Plain receiver lambda + local fun + anonymous object calling local fun.
fun casePlainObjectCall(): String {
    val out = StringBuilder()
    withSession {
        fun record(item: String) {
            out.append(analyze(item))
        }
        val visitor = object : Visitor() {
            override fun visit() {
                record("a")
            }
        }
        visitor.visit()
    }
    return out.toString()
}

// 2. Receiver lambda + local fun + anonymous object passing ::register and calling register.
fun caseAbstractProviderShape(): String {
    val out = StringBuilder()
    withSession {
        fun register(entry: String) {
            out.append(analyze(entry)).append(';')
        }
        val visitor = object : Visitor() {
            override fun visit() {
                dispatchRef(::register, "ref")
                register("direct")
            }
        }
        visitor.visit()
    }
    return out.toString()
}

// 3. Both first-use orders inside local functions (lexical first vs receiver first).
fun caseCaptureFirstUseOrders(): String {
    val out1 = StringBuilder()
    val out2 = StringBuilder()
    withSession {
        fun lexicalFirst(item: String) {
            out1.append('[')
            out1.append(analyze(item))
            out1.append(']')
        }
        fun receiverFirst(item: String) {
            val analyzed = analyze(item)
            out2.append('<').append(analyzed).append('>')
        }
        val v = object : Visitor() {
            override fun visit() {
                lexicalFirst("x")
                receiverFirst("y")
            }
        }
        v.visit()
    }
    return "$out1|$out2"
}

// 4. Transitive local functions (outer calls inner which uses receiver).
fun caseTransitiveLocalFunctions(): String {
    val out = StringBuilder()
    withSession {
        fun inner(v: String): String = analyze(v)
        fun outer(v: String) {
            out.append(inner(v))
        }
        val visitor = object : Visitor() {
            override fun visit() {
                outer("tr")
            }
        }
        visitor.visit()
    }
    return out.toString()
}

// 5. Enclosing class receiver (`this@Host`) used only through a local fun called from an object.
class Host(val prefix: String) {
    fun formatHost(v: String): String = "$prefix#$v"

    fun run(): String {
        val out = StringBuilder()
        fun emit(v: String) {
            out.append(this@Host.formatHost(v))
        }
        val visitor = object : Visitor() {
            override fun visit() {
                emit("h")
            }
        }
        visitor.visit()
        return out.toString()
    }
}

// 6. Statement-position local class calling local fun in init, member, nested object, and ctor lambda.
fun runInitBlock(block: () -> Unit) = block()

fun caseStatementLocalClass(): String {
    val out = StringBuilder()
    withSession {
        fun log(part: String) {
            out.append(analyze(part)).append(',')
        }
        class LocalVisitor : Visitor() {
            init {
                log("init")
                runInitBlock {
                    log("ctorLambda")
                }
            }

            override fun visit() {
                log("member")
                val inner = object : Visitor() {
                    override fun visit() {
                        log("nestedObj")
                    }
                }
                inner.visit()
            }
        }
        LocalVisitor().visit()
    }
    return out.toString()
}

fun box(): String {
    val r1 = casePlainObjectCall()
    if (r1 != "S:a") return "FAIL r1=$r1"
    val r2 = caseAbstractProviderShape()
    if (r2 != "S:ref;S:direct;") return "FAIL r2=$r2"
    val r3 = caseCaptureFirstUseOrders()
    if (r3 != "[S:x]|<S:y>") return "FAIL r3=$r3"
    val r4 = caseTransitiveLocalFunctions()
    if (r4 != "S:tr") return "FAIL r4=$r4"
    val r5 = Host("H").run()
    if (r5 != "H#h") return "FAIL r5=$r5"
    val r6 = caseStatementLocalClass()
    if (r6 != "S:init,S:ctorLambda,S:member,S:nestedObj,") return "FAIL r6=$r6"
    return "OK"
}

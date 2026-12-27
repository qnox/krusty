// WITH_STDLIB
// MODULE: lib
// FILE: Base.kt
package dep

open class Base {
    open fun configure(builder: String): String = "base:$builder"
}

// MODULE: main(lib)
// FILE: Sub.kt
import dep.Base

class Sub : Base() {
    override fun configure(builder: String): String = with(builder) {
        super.configure(this)
    }

    fun String.ext(): String = super.configure(this)

    fun callExt(value: String): String = value.ext()

    fun fromRecvLambda(): String.() -> String = { super.configure(this) }
}

enum class Mode {
    First {
        override fun describe(): String = "first:" + super.describe()
    },
    Second;

    open fun describe(): String = name
}

fun box(): String {
    val sub = Sub()
    val a = sub.configure("cfg")
    if (a != "base:cfg") return "configure: $a"
    val e = sub.callExt("ext")
    if (e != "base:ext") return "ext: $e"
    val f = "recv".(sub.fromRecvLambda())()
    if (f != "base:recv") return "recvLambda: $f"
    val m = Mode.First.describe()
    if (m != "first:First") return "enum: $m"
    return "OK"
}

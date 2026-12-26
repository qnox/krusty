class StrDelegate(var value: String) {
    operator fun getValue(thisRef: Any?, prop: Any?) = value
    operator fun setValue(thisRef: Any?, prop: Any?, v: String) { value = v }
}

class IntDelegate(var value: Int) {
    operator fun getValue(thisRef: Any?, prop: Any?) = value
    operator fun setValue(thisRef: Any?, prop: Any?, v: Int) { value = v }
}

open class Base(val s: String)

fun box(): String {
    var x by StrDelegate("O")
    var n by IntDelegate(1)

    val anon = object {
        val v = x
    }.v

    class WriteInit {
        init {
            x = "OK"
            n++
            n += 2
        }
    }

    class LambdaCapture(val y: String) {
        val fn = { x + y }
    }

    class LambdaWrite {
        val fn = { n++; x = "K" }
    }

    fun localRead() = x
    class LocalFunInit {
        val v = localRead()
    }

    class ObjInInit {
        val v = object {
            val inner = x
        }.inner
    }

    class ObjInMethod {
        fun m() = object {
            val inner = x
        }.inner
    }

    class ReadBothLambda {
        val fn = { x }
        fun m() = x
    }

    class PropByLazy {
        val p by lazy { x }
    }

    class Sub : Base(x)

    if (anon != "O") return "fail1"
    WriteInit()
    if (x != "OK" || n != 4) return "fail2: $x $n"
    if (LambdaCapture("!").fn() != "OK!") return "fail3"
    if (LocalFunInit().v != "OK") return "fail4"
    if (ObjInInit().v != "OK") return "fail5"
    if (ObjInMethod().m() != "OK") return "fail5b"
    val both = ReadBothLambda()
    if (both.fn() != "OK" || both.m() != "OK") return "fail6"
    if (PropByLazy().p != "OK") return "fail7"
    if (Sub().s != "OK") return "fail8"
    LambdaWrite().fn()
    if (x != "K" || n != 5) return "fail9: $x $n"

    return "OK"
}

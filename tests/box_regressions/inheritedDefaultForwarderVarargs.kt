interface VarargIn<in E>
interface VarargOut<out E>

private class BoxVarargIn : VarargIn<String>
private class BoxVarargOut : VarargOut<String>

interface VarargDefaultIface<T> {
    fun trailing(vararg xs: String): Int = xs.size
    fun middle(vararg xs: String, tail: Int): Int = xs.size + tail
    fun varianceIn(vararg xs: VarargIn<T>): Int = xs.size
    fun varianceOut(vararg xs: VarargOut<T>): Int = xs.size
    fun arrayIn(xs: Array<VarargIn<T>>): Int = xs.size
}

class VarargPlainImpl : VarargDefaultIface<String>

fun box(): String {
    val impl = VarargPlainImpl()
    if (impl.trailing("a", "b") != 2) return "fail trailing"
    if (impl.middle("a", tail = 4) != 5) return "fail middle"
    if (impl.varianceIn(BoxVarargIn()) != 1) return "fail in"
    if (impl.varianceOut(BoxVarargOut(), BoxVarargOut()) != 2) return "fail out"
    if (impl.arrayIn(arrayOf(BoxVarargIn())) != 1) return "fail arr"
    return "OK"
}

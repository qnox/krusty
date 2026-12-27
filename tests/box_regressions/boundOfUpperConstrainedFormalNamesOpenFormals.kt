interface Base<out T>

interface Nullable<out T> : Base<T>

fun <V, A : Base<V>> contains(f: () -> V, g: (A) -> Unit): String = "OK"

fun <V> use(g: (Nullable<V>) -> Unit, mk: () -> V) = contains({ mk() }, g)

fun box(): String = use<String>({}, { "x" })

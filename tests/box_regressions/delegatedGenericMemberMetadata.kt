interface GenericOps<T> {
    fun <X> echo(first: T, second: X): String
    fun <X : CharSequence> bounded(value: X): Int
    val <X> X.tagged: String
}

class GenericOpsImpl : GenericOps<String> {
    override fun <X> echo(first: String, second: X): String = "$first:$second"
    override fun <X : CharSequence> bounded(value: X): Int = value.length
    override val <X> X.tagged: String get() = "tag:$this"
}

class DelegatedGenericOps(private val impl: GenericOps<String>) : GenericOps<String> by impl

fun box(): String {
    val ops = DelegatedGenericOps(GenericOpsImpl())
    if (ops.echo("a", 1) != "a:1") return "fail echo"
    if (ops.bounded("abc") != 3) return "fail bounded"
    val t = with(ops) { 42.tagged }
    if (t != "tag:42") return "fail tagged: $t"
    return "OK"
}

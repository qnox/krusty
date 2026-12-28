package modalities

interface Source {
    fun read(): Int

    fun label(prefix: String): String

    fun twice(): Int = read() + read()

    private fun hidden(): Int = read()

    fun both(): Int = hidden()
}

abstract class Base(val seed: Int) {
    abstract fun compute(x: Int): Int

    protected abstract fun name(): String

    open fun start(): Int = compute(seed)

    internal open fun describe(): String = name()

    fun run(): Int = start()
}

open class Plain {
    open fun value(): Int = 1
}

fun drive(source: Source, base: Base, plain: Plain): Int =
    source.twice() + base.run() + plain.value() + source.read()

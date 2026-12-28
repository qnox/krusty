// What `<bound reference>.name` still reads differs by release: before 2.5.0 every bound value but
// `this` is read and discarded, so a lambda captures it; from 2.5.0 no plain read survives.
class Box(val text: String) {
    fun size() = text.length
    fun thisRead(): () -> String = { this::size.name }
    fun implicitRead(): () -> String = { ::size.name }
}

class Holder {
    companion object {
        val shared = 1
    }

    fun direct() = ::shared.name
    fun inLambda(): () -> String = { ::shared.name }
}

object Single {
    val value = 1
    fun own() = ::value.name
    fun inLambda(): () -> String = { this::value.name }
    fun inInlinedLambda() = run { this@Single::value.name }
    fun inLocalFunction(): String {
        fun read(): String {
            return ::value.name
        }
        return read()
    }
}

var sideEffects = 0
fun made(): String {
    sideEffects++
    return "made"
}

fun <T> apply1(x: T, block: T.() -> String): String = x.block()
infix fun <T> T.pipe(block: T.() -> String): String = block()
fun invoke1(block: () -> String): String = block()

fun String.namedExtension(): () -> String = { this::length.name }
fun explicitReceiver(): () -> String = with("x") { { this::length.name } }
fun labelledReceiver(): String = apply1("x", outer@{ invoke1 { ::length.name } })
fun infixReceiver(): String = "x" pipe { invoke1 { ::length.name } }
fun nestedReceiver(): String = with("x") { invoke1 { this@with::length.name } }
fun storedReceiver(): String {
    val block: String.() -> String = {
        val read = { ::length.name }
        read()
    }
    return "a".block()
}
fun localValue(): () -> String {
    val s = "x"
    return { s::length.name }
}
fun parameter(s: String): () -> String = { s::length.name }
fun destructured(p: Pair<String, String>): () -> String {
    val (a, b) = p
    return { a::length.name + b::length.name }
}
fun loopVariable(values: List<String>): String {
    var result = ""
    for (value in values) {
        result += invoke1 { value::length.name }
    }
    return result
}
fun propertyReceiver(box: Box): () -> String = { box.text::length.name }
fun callReceiver(): () -> String = { made()::length.name }
fun castReceiver(value: Any): () -> String = { (value as String)::length.name }
fun notNullReceiver(value: String?): () -> String = { value!!::length.name }

fun box(): String {
    val names = listOf(
        Box("a").thisRead()(),
        Box("a").implicitRead()(),
        Holder().direct(),
        Holder().inLambda()(),
        Single.own(),
        Single.inLambda()(),
        Single.inInlinedLambda(),
        Single.inLocalFunction(),
        "n".namedExtension()(),
        explicitReceiver()(),
        labelledReceiver(),
        infixReceiver(),
        nestedReceiver(),
        storedReceiver(),
        localValue()(),
        parameter("p")(),
        destructured("a" to "b")(),
        loopVariable(listOf("v")),
        propertyReceiver(Box("t"))(),
        callReceiver()(),
        castReceiver("c")(),
        notNullReceiver("n")(),
    )
    val expected = "size,size,shared,shared,value,value,value,value,length,length,length,length,length,length," +
        "length,length,lengthlength,length,length,length,length,length"
    return if (names.joinToString(",") == expected && sideEffects == 1) "OK" else names.toString()
}

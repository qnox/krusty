// A library function returns a bound reference to a member that a file-private class inherits
// from a public class, as kotlinx.serialization's JSON tree decoder passes a reference to
// `NamedValueDecoder.renderTagStack` through its private `AbstractJsonTreeDecoder`. The reference
// names the private class's fake override, which has no declaration of its own, so it stands for
// the public member the class inherits; the wrapper's types name the private class.
// MODULE: lib
abstract class Base(private val label: String) {
    fun tag(): String = "tag:" + label
}

private class Leaf(label: String) : Base(label)

fun tagger(label: String): () -> String {
    val leaf = Leaf(label)
    return leaf::tag
}

// MODULE: main(lib)
fun box(): String {
    val tag = tagger("x")()
    if (tag != "tag:x") return "fail: $tag"
    return "OK"
}

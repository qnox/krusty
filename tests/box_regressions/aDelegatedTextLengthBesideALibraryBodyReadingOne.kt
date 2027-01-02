// A text a class delegates, in a program whose library bodies alone read a length through
// `CharSequence`: a `StringBuilder` is one of the texts they may read.

class Text(text: CharSequence) : CharSequence by text

fun box(): String {
    val own = Text("abc")
    if (own[1] != 'b') return "own: ${own[1]}"
    val written = "${mutableSetOf("a", "b")}"
    if (written != "[a, b]") return "written: $written"
    return "OK"
}

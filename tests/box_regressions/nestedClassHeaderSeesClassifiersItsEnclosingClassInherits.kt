class Token(val label: String) { override fun toString() = "top:$label" }

sealed class Reader {
    enum class Token { BEGIN, END }
    interface Kind
}

class ValueReader : Reader() {
    class Item(val token: Token, val kind: Kind?)
    class Span(val first: Token, val last: Token = Token.END)

    fun item(token: Token) = Item(token, null)
}

fun box(): String {
    val reader = ValueReader()
    val item = reader.item(Reader.Token.BEGIN)
    val span = ValueReader.Span(Reader.Token.BEGIN)
    val top = Token("t")
    val text = "${item.token}/${span.first}-${span.last}/$top"
    return if (text == "BEGIN/BEGIN-END/top:t") "OK" else text
}

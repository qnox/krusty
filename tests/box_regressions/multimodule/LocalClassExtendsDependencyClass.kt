// An object literal and a local class extend an abstract library class whose members, abstract,
// open and inherited properties among them, a library body calls through the library's own type.
// MODULE: lib
sealed class Output {
    open val length: Long? get() = null

    open val label: String get() = "base"

    abstract class Content : Output() {
        abstract fun write(sink: StringBuilder)

        open fun note(): String = "note-base"
    }
}

fun render(content: Output.Content): String {
    val sink = StringBuilder()
    sink.append(content.label).append('/')
    content.write(sink)
    sink.append('/').append(content.length).append('/').append(content.note())
    return sink.toString()
}

// MODULE: main(lib)
fun box(): String {
    val literal = render(object : Output.Content() {
        override val length: Long? get() = 5L

        override fun write(sink: StringBuilder) {
            sink.append("literal")
        }

        override fun note(): String = "note-literal"
    })
    if (literal != "base/literal/5/note-literal") return "literal: $literal"

    class Local : Output.Content() {
        override val label: String get() = "local"

        override fun write(sink: StringBuilder) {
            sink.append("written")
        }
    }
    val local = render(Local())
    if (local != "local/written/null/note-base") return "local: $local"
    return "OK"
}

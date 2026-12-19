interface Sink<in T> { fun put(value: T): String }
interface Source<out T> { fun take(): T }
class Label(val text: String)
class Reader : Sink<Label> { override fun put(value: Label): String = value.text }
class Fixed(val label: Label) : Source<Label> { override fun take(): Label = label }
OPTIONAL_JVM_INLINE_ANNOTATION value class Plain(val sink: Sink<Label>)
OPTIONAL_JVM_INLINE_ANNOTATION value class Produced(val source: Source<Label>)
OPTIONAL_JVM_INLINE_ANNOTATION value class Wrapped<T>(val sink: Sink<T>)
OPTIONAL_JVM_INLINE_ANNOTATION value class Bounded<T : Label>(val value: T)
OPTIONAL_JVM_INLINE_ANNOTATION value class Cells<T : Label>(val cells: Array<T>)
fun plain(value: Plain): Plain = value
fun produced(value: Produced): Produced = value
fun wrapped(value: Wrapped<Label>): Wrapped<Label> = value
fun <T> generic(value: Wrapped<T>): Wrapped<T> = value
fun bounded(value: Bounded<Label>): Bounded<Label> = value
fun cells(value: Cells<Label>): Cells<Label> = value
fun box(): String {
val first = plain(Plain(Reader())).sink.put(Label("O"))
val second = generic(wrapped(Wrapped(Reader()))).sink.put(produced(Produced(Fixed(Label("K")))).source.take())
val third = bounded(Bounded(Label(""))).value.text
return first + second + third + cells(Cells(arrayOf(Label("")))).cells[0].text
}

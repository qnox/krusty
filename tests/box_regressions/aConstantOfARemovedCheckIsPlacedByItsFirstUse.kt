// WITH_STDLIB
// OPTIONAL_JVM_INLINE_ANNOTATION

// The first cast to `Label` needs no check once its box is folded away; the message of that check
// belongs to the lambda that is the first to use it, after the names of the lambdas before it.
import kotlin.time.Duration
import kotlin.time.Duration.Companion.seconds

OPTIONAL_JVM_INLINE_ANNOTATION
value class Label(val text: String)

fun read(block: () -> Any?): Any? = block()

fun box(): String {
    val duration: Any = 5.seconds
    val nullable: Any = 6.seconds
    val text: Any = Label("text")
    val name: Any = Label("n")
    if ((name as Label).text != "n") return "Label"
    if (read { duration as Duration } != duration) return "Duration"
    if (read { nullable as Duration? } != nullable) return "Duration?"
    if (read { text as Label } != text) return "captured Label"
    return "OK"
}

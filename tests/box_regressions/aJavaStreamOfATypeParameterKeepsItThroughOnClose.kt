// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: java.util.Spliterator and java.util.stream exist on the JVM only.
import java.util.Spliterator
import java.util.function.Consumer
import java.util.stream.Stream
import java.util.stream.StreamSupport

class Split<T>(val v: T) : Spliterator<T> {
    var done = false
    override fun tryAdvance(action: Consumer<in T>): Boolean {
        if (done) return false
        done = true
        action.accept(v)
        return true
    }
    override fun trySplit(): Spliterator<T>? = null
    override fun estimateSize(): Long = 1
    override fun characteristics(): Int = 0
}

fun <T> T.toStream(): Stream<T> {
    val s = Split(v = this)
    return StreamSupport.stream(s, false).onClose { s.done = true }
}

fun <T> T.streamed(): Stream<T> = Stream.of(this).onClose { }

fun box(): String {
    val first = "O".toStream().findFirst().get()
    val second = "K".streamed().findFirst().get()
    return first + second
}

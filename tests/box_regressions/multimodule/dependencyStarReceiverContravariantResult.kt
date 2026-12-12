// A dependency calls a generic function through a star-projected receiver, as kotlinx.coroutines'
// `resumeUnconfined` does with `DispatchedTask<*>.delegate`: a `Sink<in T>` read through `Job<*>`
// is the `Sink<Nothing>` kotlinc serializes, and the call binds `T` to `Nothing`.
// MODULE: lib
// FILE: Job.kt
package lib

interface Sink<in T> {
    fun put(value: T)
}

class Job<in T>(val sink: Sink<T>)

internal fun <T> Job<T>.deliver(sink: Sink<T>, count: Int): Int = count

private fun Job<*>.deliverAll(): Int = deliver(sink, 3)

fun deliver(job: Job<*>): Int = job.deliverAll()

// MODULE: main(lib)
// FILE: main.kt
import lib.Job
import lib.Sink
import lib.deliver

fun box(): String {
    val job = Job<String>(object : Sink<String> {
        override fun put(value: String) {}
    })
    val delivered = deliver(job)
    return if (delivered == 3) "OK" else "fail: $delivered"
}

import fixture.cpsstatementtail.release
import fixture.cpsstatementtail.task
import kotlin.coroutines.Continuation
import kotlin.coroutines.EmptyCoroutineContext
import kotlin.coroutines.startCoroutine

fun main() {
    var count = 0
    var completed = false
    val job: suspend () -> Unit = {
        val work = task()
        count++
        work.collect()
        count++
    }
    job.startCoroutine(object : Continuation<Unit> {
        override val context = EmptyCoroutineContext
        override fun resumeWith(result: Result<Unit>) {
            result.getOrThrow()
            completed = true
        }
    })
    check(count == 1 && !completed)
    release()
    check(count == 2 && completed)
    println("OK")
}

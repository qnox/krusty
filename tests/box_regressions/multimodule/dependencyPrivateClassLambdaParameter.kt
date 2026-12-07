// MODULE: library
// FILE: Library.kt
package fixture

interface Task {
    fun run(): String
}

fun Task.runTwice(): String = run() + run()

class Dispatcher(private val prefix: String) {
    private inner class Worker(private val task: Task) : Task {
        override fun run(): String = prefix + task.run()
    }

    private inline fun withWorker(task: Task, start: (Worker) -> String): String = start(Worker(task))

    fun dispatch(task: Task): String = withWorker(task) { worker -> worker.runTwice() }
}

// MODULE: main(library)
// FILE: Consumer.kt
package fixture

class Letter(private val letter: String) : Task {
    override fun run(): String = letter
}

fun box(): String {
    val dispatched = Dispatcher("-").dispatch(Letter("a"))
    return if (dispatched == "-a-a") "OK" else "fail: $dispatched"
}

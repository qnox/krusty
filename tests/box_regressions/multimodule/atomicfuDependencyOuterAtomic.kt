// WITH_STDLIB
// WITH_ATOMICFU
// A dependency inner class whose member updates its outer instance's atomic field, from another
// module.
// MODULE: lib
// FILE: Library.kt
package lib

import kotlinx.atomicfu.atomic

interface Task {
    fun run()
}

class Limited {
    private val runningWorkers = atomic(0)

    fun start(): Task {
        runningWorkers.incrementAndGet()
        return Worker()
    }

    fun running(): Int = runningWorkers.value

    private inner class Worker : Task {
        override fun run() {
            runningWorkers.decrementAndGet()
        }
    }
}

// MODULE: main(lib)
// FILE: main.kt
import lib.Limited

fun box(): String {
    val limited = Limited()
    val worker = limited.start()
    if (limited.running() != 1) return "fail: started ${limited.running()}"
    worker.run()
    return if (limited.running() == 0) "OK" else "fail: finished ${limited.running()}"
}

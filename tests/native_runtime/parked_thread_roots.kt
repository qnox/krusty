import java.util.concurrent.CountDownLatch

private data class Node(val value: Int, val next: Node?)

fun box(): String {
    val ready = CountDownLatch(1)
    val resumeWorker = CountDownLatch(1)
    var count = 0
    var sum = 0L
    val worker = Thread {
        var list: Node? = null
        for (value in 1..64) list = Node(value, list)
        System.gc()
        ready.countDown()
        resumeWorker.await()
        while (list != null) {
            val node = list
            sum += node.value
            count++
            list = node.next
        }
    }

    worker.start()
    ready.await()
    System.gc()
    resumeWorker.countDown()
    worker.join()
    return "count=$count sum=$sum\n"
}

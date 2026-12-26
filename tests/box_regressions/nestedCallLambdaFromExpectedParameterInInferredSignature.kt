class Job(val queuedAt: Long, val id: String)
class Workload(val jobs: List<Job>)

// The properties and function declare no type, so their signatures are inferred before any body
// is checked. `compareBy`'s lambdas take `it` from the comparator `sortedWith` expects.
class Replay(workload: Workload) {
    private val byId = workload.jobs.sortedWith(compareBy { it.id })
    private val byArrival = workload.jobs.sortedWith(compareBy({ it.queuedAt }, { it.id }))
    fun firstById() = byId.first().id
    fun firstByArrival() = byArrival.first().id
}

fun ordered(workload: Workload) = workload.jobs.sortedWith(compareBy({ it.queuedAt }, { it.id }))

fun box(): String {
    val workload = Workload(listOf(Job(2, "b"), Job(1, "c"), Job(1, "a")))
    val replay = Replay(workload)
    if (replay.firstById() != "a") return "byId: " + replay.firstById()
    if (replay.firstByArrival() != "a") return "byArrival: " + replay.firstByArrival()
    val ids = ordered(workload).map { it.id }
    return if (ids == listOf("a", "c", "b")) "OK" else ids.toString()
}

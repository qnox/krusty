class Counter(val name: String)

class Meter {
    fun counter(name: String) = Counter(name)
}

// kotlinc pushes and pops the object receiver of a store through a private default setter, and its
// pop propagation leaves a `nop` at the statement's start when its value begins on a later line.
object Metrics {
    var opened: Counter = Counter("none")
    var restarted: Counter = Counter("none")
        private set
    var failed: Counter = Counter("none")
        private set

    fun init(meter: Meter) {
        opened =
            meter
                .counter("opened")
        restarted =
            meter
                .counter("restarted")
        failed =
            meter
                .counter("failed")
        failed = meter.counter("failed again")
    }
}

fun box(): String {
    Metrics.init(Meter())
    if (Metrics.opened.name != "opened") return "fail opened: ${Metrics.opened.name}"
    if (Metrics.restarted.name != "restarted") return "fail restarted: ${Metrics.restarted.name}"
    if (Metrics.failed.name != "failed again") return "fail failed: ${Metrics.failed.name}"
    return "OK"
}

// A lambda converted to a `fun interface` that another file declares: the object answers the
// converted member, through the interface and through a parent fun interface it refines, and
// passes type checks against both. A generic fun interface converts the same way, and so does one
// whose method redeclares the same member of two unrelated parents, called through each.
// FILE: interfaces.kt

fun interface Transform {
    fun apply(value: Int): Int
}

fun interface Scaler : Transform

fun interface Mapper<T, R> {
    fun map(value: T): R
}

interface Runner {
    fun run(): Int
}

interface Task {
    fun run(): Int
}

fun interface Job : Runner, Task {
    override fun run(): Int
}

// FILE: box.kt

fun box(): String {
    val factor = 2
    val scaler = Scaler { it * factor }
    if (scaler.apply(4) != 8) return "Fail apply: ${scaler.apply(4)}"
    val transform: Transform = scaler
    if (transform.apply(5) != 10) return "Fail parent apply: ${transform.apply(5)}"
    val any: Any = scaler
    if (any !is Scaler || any !is Transform) return "Fail is"
    val mapper = Mapper<Int, String> { "v$it" }
    if (mapper.map(3) != "v3") return "Fail map: ${mapper.map(3)}"
    val job = Job { factor + 1 }
    if (job.run() != 3) return "Fail job: ${job.run()}"
    val runner: Runner = job
    if (runner.run() != 3) return "Fail runner: ${runner.run()}"
    val task: Task = job
    if (task.run() != 3) return "Fail task: ${task.run()}"
    return "OK"
}

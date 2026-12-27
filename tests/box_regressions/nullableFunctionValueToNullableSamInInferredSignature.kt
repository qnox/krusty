fun interface Job {
    fun run(): String
}

fun take(job: Job?): Job? = job

fun inferred(impl: (() -> String)?) = take(impl)

fun explicit(impl: (() -> String)?): Job? = take(impl)

fun box(): String {
    if (inferred(null) != null) return "null stays null"
    if (explicit(null) != null) return "explicit null stays null"
    val job = inferred { "OK" } ?: return "missing"
    return job.run()
}

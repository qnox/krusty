// WITH_STDLIB
// A nested class that the caller names only as the reified type argument of a library inline
// function is written into the copied body by the call site, so the caller lists it in InnerClasses.
sealed class Event {
    class Started : Event()
    class Stopped : Event()
}

class Source {
    fun events(): List<Event> = listOf(Event.Started(), Event.Stopped(), Event.Started())
}

fun box(): String {
    val started = Source().events().filterIsInstance<Event.Started>().size
    return if (started == 2) "OK" else "started $started"
}

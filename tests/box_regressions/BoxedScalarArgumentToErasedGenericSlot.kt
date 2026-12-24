class Slot<T>(val label: String)

class Recorder {
    var log = ""
    fun <T> put(slot: Slot<T>, value: T) { log += slot.label + "=" + value + ";" }
}

val number = Slot<Number>("number")
val comparable = Slot<Comparable<Int>>("comparable")
val any = Slot<Any>("any")

fun record(recorder: Recorder) {
    recorder.put(number, 42)
    recorder.put(comparable, 7)
    recorder.put(any, 'c')
}

fun box(): String {
    val recorder = Recorder()
    record(recorder)
    return if (recorder.log == "number=42;comparable=7;any=c;") "OK" else recorder.log
}

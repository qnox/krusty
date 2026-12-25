// A dependency body that calls an interface member with only the leading arguments
// (`sink.close()`, the cause a declared default) runs the member's default-argument entry on every
// lane: on Native and Wasm the body is lowered from the library's KLIB.
// MODULE: lib
interface Sink {
    fun close(cause: Throwable? = null): Boolean
}

class Pipe : Sink {
    var closedWith: Throwable? = null
    var closed = 0
    override fun close(cause: Throwable?): Boolean {
        closed++
        closedWith = cause
        return closed == 1
    }
}

interface Cell<T> {
    fun put(value: T, times: Int = 2, note: String = "n" + times): String
}

class Store<T> : Cell<T> {
    override fun put(value: T, times: Int, note: String): String = "$value*$times/$note"
}

interface Counter {
    fun seed(): Int
    fun send(value: Int, extra: Int = seed()): Int
}

class Seven : Counter {
    override fun seed(): Int = 7
    override fun send(value: Int, extra: Int): Int = value * 100 + extra
}

class Sender(private val counter: Counter) {
    fun defaulted(): Int = counter.send(1)
    fun supplied(): Int = counter.send(2, 3)
}

class Holder<T>(private val cell: Cell<T>) {
    fun once(value: T): String = cell.put(value)
    fun thrice(value: T): String = cell.put(value, 3)
    fun named(value: T): String = cell.put(value, note = "x")
}

interface Greeter {
    fun greet(name: String = "world", mark: String = "!"): String = "hello " + name + mark
}

open class Loud : Greeter {
    override fun greet(name: String, mark: String): String = super.greet(name, mark) + "/" + "" + name
}

interface Reader {
    fun <T : Any> read(fallback: T? = null, make: (Int) -> T): T
}

class Source : Reader {
    override fun <T : Any> read(fallback: T?, make: (Int) -> T): T = fallback ?: make(4)
}

class Reads(private val reader: Reader) {
    fun made(): String = reader.read { "v$it" }
    fun fallen(): String = reader.read("fallback") { "v$it" }
}

class Owner(private val sink: Sink) {
    fun finish(): Boolean = sink.close()
    fun fail(): Boolean = sink.close(IllegalStateException("boom"))
}

// MODULE: main(lib)
fun box(): String {
    val pipe = Pipe()
    val owner = Owner(pipe)
    if (!owner.finish()) return "FAIL first close"
    if (pipe.closedWith != null) return "FAIL cause ${pipe.closedWith}"
    if (owner.fail()) return "FAIL second close"
    if (pipe.closedWith?.message != "boom") return "FAIL cause ${pipe.closedWith}"
    val holder = Holder(Store<String>())
    if (holder.once("a") != "a*2/n2") return "FAIL once ${holder.once("a")}"
    if (holder.thrice("b") != "b*3/n3") return "FAIL thrice ${holder.thrice("b")}"
    if (holder.named("c") != "c*2/x") return "FAIL named ${holder.named("c")}"
    val sender = Sender(Seven())
    if (sender.defaulted() != 107) return "FAIL this default ${sender.defaulted()}"
    if (sender.supplied() != 203) return "FAIL supplied ${sender.supplied()}"
    if (Loud().greet("x", "y") != "hello xy/x") return "FAIL super ${Loud().greet("x", "y")}"
    val reads = Reads(Source())
    if (reads.made() != "v4") return "FAIL generic default ${reads.made()}"
    if (reads.fallen() != "fallback") return "FAIL generic supplied ${reads.fallen()}"
    return "OK"
}

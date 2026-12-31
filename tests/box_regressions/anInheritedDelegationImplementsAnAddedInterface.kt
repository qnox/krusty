// A class inherits members its superclass supplies by delegation, and adds an interface that asks for
// members of the same signatures. The inherited ones implement it, in whichever file each stands.

// FILE: declarations.kt
interface Source {
    val name: String
    var count: Int
    fun f(): String
    fun g(x: Int): Int
}

interface Channel<E> {
    var last: E
    fun send(element: E): E
}

object Delegate : Source {
    override val name = "delegate"
    override var count = 1
    override fun f() = "f"
    override fun g(x: Int) = x + 1
}

class IntSink : Channel<Int> {
    override var last = 5
    override fun send(element: Int): Int = element * 2
}

open class Delegating(source: Source) : Source by source
open class Ints(channel: Channel<Int>) : Channel<Int> by channel

interface AddedThere {
    val name: String
    var count: Int
    fun f(): String
    fun g(x: Int): Int
}

class There(source: Source) : Delegating(source), AddedThere

// FILE: main.kt
interface Added {
    val name: String
    var count: Int
    fun f(): String
    fun g(x: Int): Int
}

interface AddedInts {
    var last: Int
    fun send(element: Int): Int
}

interface AddedChannel<T> {
    var last: T
    fun send(element: T): T
}

class Here(source: Source) : Delegating(source), Added
open class Through(source: Source) : Delegating(source)
class Further(source: Source) : Through(source), Added
class Both(source: Source) : Delegating(source), Added, AddedThere
class HereInts(channel: Channel<Int>) : Ints(channel), AddedInts
class HereChannel(channel: Channel<Int>) : Ints(channel), AddedChannel<Int>

fun use(added: Added): String {
    added.count += 1
    return added.name + added.count + added.f() + added.g(1)
}

fun useThere(added: AddedThere): String {
    added.count += 1
    return added.name + added.count + added.f() + added.g(1)
}

fun <T> useChannel(channel: AddedChannel<T>, value: T): String {
    val sent = channel.send(value)
    channel.last = sent
    return "" + channel.last + sent
}

fun box(): String {
    if (use(Here(Delegate)) != "delegate2f2") return "here"
    if (use(Further(Delegate)) != "delegate3f2") return "further"
    if (useThere(There(Delegate)) != "delegate4f2") return "there"
    if (use(Both(Delegate)) != "delegate5f2") return "both"
    if (useThere(Both(Delegate)) != "delegate6f2") return "both there"
    val ints: AddedInts = HereInts(IntSink())
    ints.last = ints.send(3)
    if (ints.last != 6) return "ints: " + ints.last
    if (useChannel(HereChannel(IntSink()), 4) != "88") return "channel"
    return "OK"
}

// A property typed `Unit` holds a value like any other: its getter returns it, also where the
// getter overrides a generic declaration or forwards to a delegate.

interface Channel<E> {
    var last: E
    val fixed: E
    fun send(element: E): E
}

class Units : Channel<Unit> {
    var reads = 0
    override var last = Unit
    override val fixed: Unit
        get() = count()

    private fun count() {
        reads++
    }

    override fun send(element: Unit) = element
}

open class OverUnits(channel: Channel<Unit>) : Channel<Unit> by channel

class MoreUnits(channel: Channel<Unit>) : OverUnits(channel) {
    override val fixed: Unit get() = super.fixed
    override fun send(element: Unit): Unit = super.send(element)
}

open class Holder {
    open val held: Any = 1
}

class UnitHolder : Holder() {
    override val held: Unit = Unit
}

// The delegated property is typed `Unit` itself, with a default getter, without one, or mutable.
interface Noted {
    val noted: Unit get() = note()
    val plain: Unit
    var changed: Unit
}

var notes = 0

fun note() {
    notes++
}

class Notes : Noted {
    override val plain: Unit get() = note()
    override var changed: Unit = Unit
}

class OverNotes(noted: Noted) : Noted by noted

fun readNotes(noted: Noted): Boolean {
    noted.changed = noted.plain
    val first = noted.noted
    val second = noted.plain
    val third = noted.changed
    return first == Unit && second == Unit && third == Unit
}

interface Kept<T> {
    val kept: T
    val again: T get() = kept
    fun keep(): T = kept
}

class KeptNote : Kept<Unit> {
    override val kept: Unit get() = note()
}

fun <T> readKept(kept: Kept<T>): List<T> = listOf(kept.again, kept.keep())

// A setter with a default body takes the singleton, also where a class only inherits it.
interface Loud {
    var loud: Unit
        get() = note()
        set(value) {
            if (value == Unit) note()
        }
}

class LoudNote : Loud

fun <E> read(channel: Channel<E>): List<E> {
    channel.last = channel.fixed
    return listOf(channel.last, channel.fixed, channel.send(channel.last))
}

fun box(): String {
    val units = Units()
    if (read(units) != listOf(Unit, Unit, Unit) || units.reads != 2) return "units: ${units.reads}"
    val over = OverUnits(units)
    if (read(over) != listOf(Unit, Unit, Unit) || units.reads != 4) return "over: ${units.reads}"
    val last: Any = over.last
    val fixed: Any = over.fixed
    if (last != Unit || fixed != Unit) return "direct: $last $fixed"
    if (!readNotes(Notes()) || notes != 3) return "notes: $notes"
    val overNotes = OverNotes(Notes())
    if (!readNotes(overNotes) || notes != 6) return "over notes: $notes"
    val noted = overNotes.noted
    val changed = overNotes.changed
    if (noted != Unit || changed != Unit || notes != 7) return "direct notes: $notes"
    if (readKept(KeptNote()) != listOf(Unit, Unit) || notes != 9) return "kept: $notes"
    val louder = LoudNote()
    louder.loud = louder.loud
    if (notes != 11) return "loud: $notes"
    val more = MoreUnits(units)
    if (read(more) != listOf(Unit, Unit, Unit) || units.reads != 7) return "more: ${units.reads}"
    val holder: Holder = UnitHolder()
    return if (holder.held == Unit) "OK" else "held: ${holder.held}"
}

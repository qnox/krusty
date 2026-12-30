// The accessors a class forwards with take and return the `Unit` singleton for a caller of another
// file and for a subclass's `super` access as well.

// FILE: delegating.kt
interface Channel<E> {
    var last: E
    val fixed: E
}

interface Noted {
    val noted: Unit get() = note()
    var changed: Unit
}

var notes = 0

fun note() {
    notes++
}

class Units : Channel<Unit> {
    override var last = Unit
    override val fixed: Unit get() = note()
}

class Notes : Noted {
    override var changed: Unit = Unit
}

open class OverUnits(channel: Channel<Unit>) : Channel<Unit> by channel

open class OverNotes(noted: Noted) : Noted by noted

class MoreUnits(channel: Channel<Unit>) : OverUnits(channel) {
    override val fixed: Unit get() = super.fixed
    override var last: Unit
        get() = super.last
        set(value) {
            note()
            super.last = value
        }
}

class MoreNotes(noted: Noted) : OverNotes(noted) {
    override val noted: Unit
        get() {
            val answer = super.noted
            return answer
        }
    override var changed: Unit
        get() = super.changed
        set(value) {
            note()
        }
}

// FILE: main.kt
fun units(channel: OverUnits): Boolean {
    channel.last = channel.fixed
    val last = channel.last
    val fixed = channel.fixed
    return last == Unit && fixed == Unit
}

fun notes(noted: OverNotes): Boolean {
    noted.changed = noted.noted
    val changed = noted.changed
    val read = noted.noted
    return changed == Unit && read == Unit
}

fun moreUnits(channel: Channel<Unit>): Boolean {
    channel.last = channel.fixed
    val last = channel.last
    val fixed = channel.fixed
    return last == Unit && fixed == Unit
}

fun moreNotes(noted: MoreNotes): Boolean {
    noted.changed = noted.noted
    val changed = noted.changed
    val read = noted.noted
    return changed == Unit && read == Unit
}

fun box(): String {
    if (!units(OverUnits(Units())) || notes != 2) return "units: $notes"
    if (!notes(OverNotes(Notes())) || notes != 4) return "notes: $notes"
    if (!moreUnits(MoreUnits(Units())) || notes != 7) return "more units: $notes"
    if (!moreNotes(MoreNotes(Notes())) || notes != 10) return "more notes: $notes"
    val channel: Channel<Unit> = MoreUnits(OverUnits(Units()))
    channel.last = channel.fixed
    return if (channel.last == Unit && notes == 12) "OK" else "channel: $notes"
}

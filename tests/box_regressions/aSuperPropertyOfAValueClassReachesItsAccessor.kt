// An override reads and writes the property it overrides through `super`. The property's accessors
// carry a value class as its underlying value, so the calls name the accessors by that signature.

OPTIONAL_JVM_INLINE_ANNOTATION
value class Meters(val value: Int)

OPTIONAL_JVM_INLINE_ANNOTATION
value class Label(val text: String)

interface Named {
    val label: Label
        get() = Label("named")
}

open class Track<T>(open var mark: T) : Named {
    open val length: Meters = Meters(3)
    open var goal: Meters = Meters(5)
    open var spare: Meters? = null
    open var laps: UInt = 4294967295u
    open var pace: ULong? = 7uL
    internal open var hidden: Meters = Meters(9)
    override val label: Label
        get() = Label(super.label.text + " track")
}

class Circuit : Track<Meters>(Meters(1)) {
    override var mark: Meters
        get() = Meters(super.mark.value + 1)
        set(value) {
            super.mark = Meters(value.value * 10)
        }
    override val length: Meters
        get() = Meters(super.length.value * 2)
    override var goal: Meters
        get() = super.goal
        set(value) {
            super.goal = Meters(value.value + super.goal.value)
        }
    override var spare: Meters?
        get() = super.spare ?: super.length
        set(value) {
            super.spare = value
        }
    override var laps: UInt
        get() = super.laps
        set(value) {
            super.laps = value + 1u
        }
    override var pace: ULong?
        get() = super.pace
        set(value) {
            super.pace = value ?: super.pace
        }
    override var hidden: Meters
        get() = super.hidden
        set(value) {
            super.hidden = Meters(-value.value)
        }
    override val label: Label
        get() = Label(super.label.text + " circuit")

    inner class Marshal {
        fun move(by: UInt): UInt {
            val moved = super@Circuit.laps + by
            super@Circuit.laps = moved
            return super@Circuit.laps
        }

        fun read(): () -> Meters = { super@Circuit.goal }
    }
}

fun box(): String {
    val circuit = Circuit()
    val track: Track<Meters> = circuit
    val before = "${track.mark} ${track.length} ${track.goal} ${track.spare} ${track.laps} ${track.pace}"
    if (before != "Meters(value=2) Meters(value=6) Meters(value=5) Meters(value=3) 4294967295 7") return before
    circuit.mark = Meters(4)
    track.goal = Meters(6)
    track.spare = Meters(8)
    track.laps = 1u
    track.pace = null
    track.hidden = Meters(2)
    val after = "${track.mark} ${track.goal} ${track.spare} ${track.laps} ${track.pace} ${track.hidden}"
    if (after != "Meters(value=41) Meters(value=11) Meters(value=8) 2 7 Meters(value=-2)") return after
    if (track.label.text != "named track circuit") return track.label.text
    val marshal = circuit.Marshal()
    val moved = marshal.move(4294967295u)
    if (moved != 1u) return "moved: $moved"
    val goal = marshal.read()()
    return if (goal == Meters(11)) "OK" else "goal: $goal"
}

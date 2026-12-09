// MODULE: lib
// FILE: States.kt
package fixture

// A subclass's property accessors call its superclass's accessors through `super`, as
// kotlinx-coroutines' `AbstractCoroutine.isActive` returns `super.isActive` of `JobSupport`.
open class State {
    private var phase = 0
    var reads = 0

    open val isActive: Boolean
        get() {
            reads += 1
            return phase == 1
        }

    open var label: String = "new"
        set(value) {
            field = "$value@$phase"
        }

    fun start() {
        phase = 1
    }
}

open class Tracked : State() {
    var writes = 0

    final override val isActive: Boolean
        get() = super.isActive

    override var label: String
        get() = "[" + super.label + "]"
        set(value) {
            writes += 1
            super.label = value
        }
}

fun tracked(): Tracked = Tracked()

fun describe(state: State): String = "${state.isActive}:${state.label}"

// MODULE: main(lib)
// FILE: Consumer.kt
package fixture

fun box(): String {
    val state = tracked()
    if (describe(state) != "false:[new]") return "initial ${describe(state)}"
    state.label = "ready"
    state.start()
    if (describe(state) != "true:[ready@0]") return "started ${describe(state)}"
    state.label = "go"
    if (state.label != "[go@1]") return "label ${state.label}"
    if (state.reads != 2 || state.writes != 2) return "counts ${state.reads} ${state.writes}"
    return "OK"
}

// WITH_STDLIB
// A library member's body reads the callback list of a star-projected generic holder, casts it to
// the pipeline's own callback type and answers it, as ktor's `Pipeline.interceptorsForPhase` does.
// The callback type is a suspend function whose receiver and parameter are the holder's type
// arguments, so projecting the holder's arguments approximates them differently in each position.
// MODULE: lib
// FILE: Pipeline.kt
package lib

class Context<S : Any, C : Any>(val subject: S, val call: C)

typealias Callback<S, C> = suspend Context<S, C>.(S) -> Unit

class Phase(val name: String)

class PhaseContent<S : Any, C : Any>(val phase: Phase) {
    val interceptors = ArrayList<Callback<S, C>>()

    fun sharedInterceptors(): MutableList<Callback<S, C>> = interceptors
}

class Pipeline<S : Any, C : Any> {
    private val phases = ArrayList<Any>()

    fun register(phase: Phase) {
        phases.add(PhaseContent<S, C>(phase))
    }

    @Suppress("UNCHECKED_CAST")
    fun interceptorsForPhase(phase: Phase): List<Callback<S, C>> {
        val content = phases.filterIsInstance<PhaseContent<*, *>>().firstOrNull { it.phase == phase }
        return (content?.sharedInterceptors() as List<Callback<S, C>>?) ?: emptyList()
    }
}

// MODULE: main(lib)
// FILE: main.kt
import lib.Phase
import lib.Pipeline

fun box(): String {
    val pipeline = Pipeline<String, String>()
    val phase = Phase("call")
    if (pipeline.interceptorsForPhase(phase).size != 0) return "fail: unregistered"
    pipeline.register(phase)
    if (pipeline.interceptorsForPhase(phase).size != 0) return "fail: empty"
    return "OK"
}

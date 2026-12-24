// A generated property-reference carrier is not a subclass, so it cannot directly invoke a
// protected accessor declared in another package. The subclass that contains the reference owns
// the static bridge; getter and setter remain independent for a public property with a protected
// setter. The identifiers are deliberately repository-local rather than stdlib spellings so this
// exercises generic visibility realization.
// FILE: Vessel.kt

package sample.origin

open class Vessel {
    protected var signal: String = "initial"
    var readable: String = "readable"
        protected set
}
// FILE: Receiver.kt

package sample.consumer

class Receiver : sample.origin.Vessel() {
    fun protectedReference() = this::signal
    fun narrowedReference() = this::readable
}
// FILE: Main.kt

fun box(): String {
    val receiver = sample.consumer.Receiver()
    val protected = receiver.protectedReference()
    protected.set("protected")
    val narrowed = receiver.narrowedReference()
    narrowed.set("setter")
    return if (protected.get() + ":" + narrowed.get() == "protected:setter") "OK" else "fail"
}

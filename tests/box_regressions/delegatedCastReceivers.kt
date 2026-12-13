class CastReceiver(var text: String)

val stableCastReceiver: Any = CastReceiver("first")
val invalidCastReceiver: Any = "wrong type"
var mutableCastReceiver: Any = CastReceiver("stored")

class StableCastDelegate {
    var text by (stableCastReceiver as CastReceiver)::text
}

class FailingCastDelegate {
    val text by (invalidCastReceiver as CastReceiver)::text
}

class MutableCastDelegate {
    val text by (mutableCastReceiver as CastReceiver)::text
}

fun box(): String {
    val stable = StableCastDelegate()
    if (stable.text != "first") return "failed initial read"
    stable.text = "updated"
    if (stable.text != "updated") return "failed write"

    val mutable = MutableCastDelegate()
    mutableCastReceiver = CastReceiver("new")
    if (mutable.text != "stored") return "reevaluated mutable receiver"

    try {
        FailingCastDelegate()
    } catch (expected: ClassCastException) {
        return "OK"
    }
    return "failed to cast during construction"
}

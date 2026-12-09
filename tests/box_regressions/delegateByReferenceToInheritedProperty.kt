// A property delegated to a reference to an inherited property of its own class reflects on the
// class the reference was written on, and reads through it, as kotlinc does.

open class Holder {
    var label: String = "base"
}

class User : Holder() {
    var viaDelegate: String by this::label
}

fun box(): String {
    val user = User()
    if (user.viaDelegate != "base") return "Fail read: ${user.viaDelegate}"
    user.viaDelegate = "OK"
    return user.label
}

// `Delegates.observable` and `Delegates.vetoable` are public inline members of a library object.
// kotlinc inlines every call to an inline member, so each delegate is a regenerated copy of the
// callee's anonymous `ObservableProperty`, in a property initializer and in a function body.
import kotlin.properties.Delegates
import kotlin.properties.ReadWriteProperty

val log = StringBuilder()

class User {
    var name: String by Delegates.observable("<no name>") { _, old, new -> log.append("$old -> $new;") }
    var age: Int by Delegates.vetoable(0) { _, _, new -> new >= 0 }
}

fun local(): String {
    val delegate: ReadWriteProperty<Any?, String> =
        Delegates.observable("a") { property, old, new -> log.append("${property.name}: $old -> $new;") }
    var value by delegate
    value = "b"
    return value
}

fun box(): String {
    val user = User()
    user.name = "first"
    user.age = -1
    user.age = 3
    val local = local()
    val expected = "<no name> -> first;value: a -> b;"
    return if (log.toString() == expected && user.age == 3 && local == "b") "OK" else log.toString()
}

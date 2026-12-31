class Entry(val label: String, val required: Boolean, val note: String? = null)

class Settings {
    var note: String? = null
}

class Registry {
    val entries = mutableMapOf<String, Entry>()

    // `apply` takes the function-typed parameter itself, so kotlinc cannot read that call's
    // arguments in place. It then stores the arguments of every inline call in the method, the
    // `entries[name] = ...` operator call included.
    fun register(name: String, configure: Settings.() -> Unit): Settings {
        val settings = Settings().apply(configure)
        entries[name] = Entry(name, true, settings.note)
        return settings
    }
}

fun box(): String {
    val registry = Registry()
    val settings = registry.register("a") { note = "n" }
    if (settings.note != "n") return "fail settings"
    val entry = registry.entries["a"] ?: return "fail entry"
    if (entry.label != "a" || !entry.required || entry.note != "n") return "fail values"
    return "OK"
}

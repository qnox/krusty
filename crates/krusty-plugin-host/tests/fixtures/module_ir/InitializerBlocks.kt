package initializers

fun note(message: String) {
    println(message)
}

class Cache(val directory: String, size: Int) {
    val name: String = directory

    init {
        note(name)
    }

    val limit: Int = size

    init {
        val doubled = size + limit
        note("$directory $doubled")
    }

    constructor(directory: String) : this(directory, 16)

    fun describe(): String = name
}

object Registry {
    init {
        note("registry")
    }
}

class Holder {
    init {}

    companion object {
        init {
            note("companion")
        }
    }
}

class Secondary {
    init {
        note("secondary")
    }

    constructor(value: Int) {
        note("constructed $value")
    }
}

package writes

class Cache(directory: String) {
    val name: String
    val size: Int
    var hits: Int = 0

    init {
        name = directory
        this.size = directory.length
        hits = size
        this.hits = 0
    }
}

class Secondary {
    val value: Int

    constructor(value: Int) {
        this.value = value
    }
}

object Registry {
    val name: String

    init {
        name = "registry"
    }
}

class Qualified {
    val written: Int
    val implied: Int
    var stored: Int

    constructor(value: Int) {
        this.written = value
        implied = value
        this.stored = value
    }
}

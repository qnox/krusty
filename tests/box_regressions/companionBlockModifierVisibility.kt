// KOTLINC_VERSION: [2.5.0,)

// LANGUAGE: +CompanionBlocksAndExtensions

open class ProtectedOwner {
    companion {
        protected fun read() = value
        protected lateinit var value: String
    }
}

class ProtectedChild : ProtectedOwner() {
    fun exercise(): String {
        ProtectedOwner.value = "O"
        return ProtectedOwner.read()
    }
}

enum class ProtectedChoice {
    First;
    companion {
        protected lateinit var value: String
        protected fun read() = value
    }

    fun exercise(): String {
        value = "K"
        return read()
    }
}

interface ProtectedControl {
    companion {
        internal val suffix = ""
    }
}

fun box(): String = ProtectedChild().exercise() + ProtectedChoice.First.exercise() + ProtectedControl.suffix

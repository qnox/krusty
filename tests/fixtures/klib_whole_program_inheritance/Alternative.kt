package owner

interface AlternateCounter {
    fun count(extra: Int): Int
}

interface ChildCounter : AlternateCounter

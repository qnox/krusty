// LANGUAGE: +StrictEquals

interface Ordered {
    override fun equals(@EqualityBound(Ordered::class) other: Any?): Boolean
}

interface Indexed {
    override fun equals(@EqualityBound(Indexed::class) other: Any?): Boolean
}

interface Combined : Ordered, Indexed {
    override fun equals(other: Any?): Boolean
}

interface Narrower : Ordered {
    override fun equals(@EqualityBound(Narrower::class) other: Any?): Boolean
}

interface Acceptable : Ordered, Narrower {
    override fun equals(other: Any?): Boolean
}

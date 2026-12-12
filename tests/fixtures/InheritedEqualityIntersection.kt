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

interface GenericParent<T : CharSequence> {
    override fun equals(@EqualityBound(GenericParent::class) other: Any?): Boolean
}

interface GenericChild<T : CharSequence> : GenericParent<T> {
    val text: T
    override fun equals(@EqualityBound(GenericChild::class) other: Any?): Boolean
}

interface GenericCombined<T : CharSequence> : GenericParent<T>, GenericChild<T> {
    override fun equals(other: Any?): Boolean
}

fun readBound(receiver: GenericCombined<*>, candidate: Any): Int =
    if (receiver.equals(candidate)) candidate.text.length else 0

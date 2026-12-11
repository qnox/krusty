class PlainSink<T> : Sink<T>() {
    override fun put(value: T) {}
}

class PlainTaker : Taker() {
    override fun <K> take(key: K) {}
}

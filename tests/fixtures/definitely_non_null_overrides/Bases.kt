abstract class Sink<T> {
    abstract fun put(value: T & Any)
}

abstract class Taker {
    abstract fun <K> take(key: K & Any)
}

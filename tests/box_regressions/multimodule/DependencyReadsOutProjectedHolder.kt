// A smart cast of a generic key lets its lookup use an Any?-typed slot. In the
// default expression the invariant value holder is read through the projected key.
// MODULE: lib
class ValueHolder<T>(val value: T)
class Key<T>(val defaultValueHolder: ValueHolder<T>)

private fun lookup(key: Key<Any?>): ValueHolder<Any?>? =
    if (key.defaultValueHolder.value == null) ValueHolder("cached") else null

@Suppress("UNCHECKED_CAST")
fun <T> read(key: Key<T>): T =
    (lookup(key as Key<Any?>) ?: key.defaultValueHolder).value as T

// MODULE: main(lib)
fun box(): String {
    if (read(Key(ValueHolder<String?>(null))) != "cached") return "failed lookup"
    return read(Key(ValueHolder("OK")))
}

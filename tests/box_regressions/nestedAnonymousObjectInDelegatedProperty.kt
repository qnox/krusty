// WITH_STDLIB
import kotlin.properties.ReadWriteProperty
import kotlin.reflect.KProperty

interface Item {
    fun value(): String
}

interface Holder {
    fun read(): String
}

interface WritableHolder : Holder {
    fun write(next: Item): String
}

private class SimpleDelegate<T>(private var current: T) : ReadWriteProperty<Any?, T> {
    override fun getValue(thisRef: Any?, property: KProperty<*>): T = current

    override fun setValue(thisRef: Any?, property: KProperty<*>, value: T) {
        current = value
    }
}

private fun <T> lazyProp(init: () -> T): ReadWriteProperty<Any?, T> {
    var cached: T? = null
    return object : ReadWriteProperty<Any?, T> {
        override fun getValue(thisRef: Any?, property: KProperty<*>): T {
            if (cached == null) {
                cached = init()
            }
            @Suppress("UNCHECKED_CAST")
            return cached as T
        }

        override fun setValue(thisRef: Any?, property: KProperty<*>, value: T) {
            cached = value
        }
    }
}

class OuterFactory(private val prefix: String) {
    fun createLazy(): Holder = object : Holder {
        val lazyItem: Item by lazy {
            object : Item {
                override fun value(): String = "lazy"
            }
        }

        override fun read(): String = lazyItem.value()
    }

    fun createDelegated(): WritableHolder = object : WritableHolder {
        var delegatedItem: Item by lazyProp {
            object : Item {
                override fun value(): String = "prop"
            }
        }

        override fun read(): String = delegatedItem.value()

        override fun write(next: Item): String {
            delegatedItem = next
            return delegatedItem.value()
        }
    }

    fun createRetry(): Holder = object : Holder {
        var retryItem: Any by lazyProp {
            object : Item {
                override fun value(): String = "retry"
            }
        }

        override fun read(): String = (retryItem as Item).value()
    }

    fun createCapturing(tag: String): Holder = object : Holder {
        var capturingItem: Item by SimpleDelegate(
            object : Item {
                override fun value(): String = "$prefix:$tag"
            },
        )

        override fun read(): String = capturingItem.value()
    }

    fun createLocal(): String {
        class LocalHolder : Holder {
            val lazyItem: Item by lazy {
                object : Item {
                    override fun value(): String = "local"
                }
            }

            override fun read(): String = lazyItem.value()
        }
        return LocalHolder().read()
    }
}

fun box(): String {
    val factory = OuterFactory("outer")
    if (factory.createLazy().read() != "lazy") return "lazy"

    val delegated = factory.createDelegated()
    if (delegated.read() != "prop") return "prop"
    val next = delegated.write(
        object : Item {
            override fun value(): String = "next"
        },
    )
    if (next != "next") return "next: $next"

    if (factory.createRetry().read() != "retry") return "retry"
    if (factory.createCapturing("arg").read() != "outer:arg") return "capturing"
    if (factory.createLocal() != "local") return "local"
    return "OK"
}

import kotlin.reflect.KProperty

class IntDelegate(private val value: Int) {
    operator fun getValue(thisRef: Any?, property: KProperty<*>): Int = value
}

class PropInitContainer {
    fun sibling(): Int = 1

    val propInit: Int = run {
        class LocalInit {
            fun value(v: Int = 3): Int = v
        }
        LocalInit().value()
    }
}

class PropGetterContainer {
    val propGetter: Int
        get() {
            class LocalGetter {
                fun delta(v: Int = 4): Int = v
            }
            return LocalGetter().delta()
        }
}

class PropSetterContainer {
    var backing: Int = 0
    var propSetter: Int
        get() = backing
        set(input) {
            class LocalSetter {
                fun scale(v: Int = 2): Int = v
            }
            backing = input + LocalSetter().scale()
        }
}

class PropDelegateContainer {
    val propDelegated: Int by IntDelegate(run {
        class LocalDelegateDefault {
            fun amount(v: Int = 5): Int = v
        }
        LocalDelegateDefault().amount()
    })
}

class InitContainer(seed: Int) {
    var trace: Int = 0

    init {
        class LocalInInit {
            fun step(v: Int = 7): Int = v
        }
        trace += seed + LocalInInit().step()
    }

    fun sibling(): Int = 20
}

class SecondaryCtorContainer(seed: Int) {
    var trace: Int = seed

    constructor(base: Int, extra: Int) : this(base) {
        class LocalInSecondaryCtor {
            fun bonus(v: Int = 9): Int = v
        }
        trace += extra + LocalInSecondaryCtor().bonus()
    }

    fun sibling(): Int = 30
}

class MethodDefaultsContainer {
    fun unrelatedSibling(): Int = 100

    fun memberWithOwnAndLocalDefaults(outer: Int = 11): Int {
        class LocalInMethod {
            fun combine(inner: Int = 12, extra: Int = 13) = outer + inner + extra
        }
        return LocalInMethod().combine()
    }
}

class WorkerContainer {
    fun sibling(): Int = 40

    fun localClassSiblingMethodsAndProperties(): Int {
        class Worker {
            fun before(): Int = 14
            val inferredProp = 15
            fun defaulted(a: Int = 16) = before() + inferredProp + a + after()
            fun after(): Int = 17
            fun makeObject() = object {
                fun read(delta: Int = 18): Int = inferredProp + delta
            }
        }
        val worker = Worker()
        return worker.defaulted() + worker.makeObject().read()
    }
}

enum class EnumContainer {
    FIRST {
        override fun compute(): Int {
            class LocalInEnumMethod {
                fun step(v: Int = 21): Int = v
            }
            return LocalInEnumMethod().step()
        }
    },
    SECOND {
        fun readBase(v: Int = base()): Int = v + 1

        override fun compute(): Int = readBase()
    };

    fun base(): Int = 3

    abstract fun compute(): Int
}

fun topLevelWithOwnAndLocalDefaults(outer: Int = 22): Int {
    class LocalTop {
        fun nested() = object {
            fun value(v: Int = 23, inner: Int = 24): Int = outer + v + inner
        }
    }
    val host = object {
        fun compute(): Int {
            class InnerLocal {
                fun k(v: Int = 25): Int = v
            }
            return InnerLocal().k()
        }
    }
    return LocalTop().nested().value() + host.compute()
}

fun box(): String {
    val propSetter = PropSetterContainer()
    propSetter.propSetter = 8
    val initHolder = InitContainer(1)
    val ctorHolder = SecondaryCtorContainer(1, 2)
    val methodHolder = MethodDefaultsContainer()
    val workerHolder = WorkerContainer()
    val sum = PropInitContainer().propInit +
        PropInitContainer().sibling() +
        PropGetterContainer().propGetter +
        propSetter.propSetter +
        PropDelegateContainer().propDelegated +
        initHolder.trace +
        initHolder.sibling() +
        ctorHolder.trace +
        ctorHolder.sibling() +
        methodHolder.unrelatedSibling() +
        methodHolder.memberWithOwnAndLocalDefaults() +
        workerHolder.sibling() +
        workerHolder.localClassSiblingMethodsAndProperties() +
        EnumContainer.FIRST.compute() +
        EnumContainer.SECOND.compute() +
        topLevelWithOwnAndLocalDefaults()
    // 3 + 1 + 4 + 10 + 5 + 8 + 20 + 12 + 30 + 100 + 36 + 40 + 95 + 21 + 4 + 94 = 483
    return if (sum == 483) "OK" else "FAIL: $sum"
}

// WITH_STDLIB
// MODULE: lib
// FILE: Library.kt
package fixture

fun String.boundReferenceAppend(value: String): String = "$this$value"
fun String.otherBoundReferenceAppend(value: String): String = "$value$this"

fun makeBoundReference(prefix: String): (String) -> String = prefix::boundReferenceAppend
inline fun inlineMakeBoundReference(prefix: String): (String) -> String =
    prefix::boundReferenceAppend
fun makeOtherBoundReference(prefix: String): (String) -> String = prefix::otherBoundReferenceAppend

fun makeComputedBoundReference(receiver: () -> String): (String) -> String =
    receiver()::boundReferenceAppend
inline fun inlineMakeComputedBoundReference(noinline receiver: () -> String): (String) -> String =
    receiver()::boundReferenceAppend

fun Int.boundReferenceAdd(value: Int): Int = this + value
fun makeBoundIntReference(receiver: Int): (Int) -> Int = receiver::boundReferenceAdd
inline fun inlineMakeBoundIntReference(receiver: Int): (Int) -> Int = receiver::boundReferenceAdd

fun boundReferenceThenLocalClass(prefix: String): (String) -> String {
    val saved = prefix::boundReferenceAppend
    class Local
    return saved
}

fun boundReferenceThenLocalFunction(prefix: String): (String) -> String {
    val saved = prefix::boundReferenceAppend
    fun local() {}
    return saved
}

fun boundReferenceThenGenericLocalFunction(prefix: String): (String) -> String {
    val saved = prefix::boundReferenceAppend
    fun <T> local(value: T): T = value
    return local(saved)
}

fun boundReferenceThenDefaultedLocalFunction(prefix: String): (String) -> String {
    val saved = prefix::boundReferenceAppend
    fun local(value: String = "") = value
    local()
    return saved
}

fun <T> separated(items: List<T>, separator: String): String {
    fun <R> List<R>.joinFrom(depth: Int): String =
        if (isEmpty()) "" else first().toString() + (if (size > 1) separator else "") +
            drop(1).joinFrom(depth + 1)
    return items.joinFrom(0)
}

fun localClassUsedFromProperties(value: String): String {
    class Stored {
        fun read(): String = value
    }
    class Loaded {
        fun read(): String = value
    }
    class Written {
        fun read(): String = value
    }
    val objectWithProperties = object {
        val stored = Stored()
        val loaded: String
            get() = Loaded().read()
        var written = ""
            set(suffix) {
                field = Written().read() + suffix
            }
    }
    objectWithProperties.written = "!"
    return objectWithProperties.stored.read() + objectWithProperties.loaded + objectWithProperties.written
}

fun localClassDeclaredInMember(value: String): String {
    val enclosing = object {
        fun read(): String {
            class Nested {
                fun captured(): String = value
            }
            return Nested().captured()
        }
    }
    return enclosing.read()
}
fun namedLocalClassifier(): Any {
    class Named
    return Named()
}

fun anonymousLocalClassifier(): Any = object {}
// MODULE: main(lib)
// FILE: Consumer.kt
package fixture
var boundReferenceEffects = 0
fun boundReferenceReceiver(value: String): String {
    boundReferenceEffects = boundReferenceEffects * 10 + 1
    return value
}
fun boundReferenceArgument(value: String): String {
    boundReferenceEffects = boundReferenceEffects * 10 + 2
    return value
}

var boundIntReferenceEvaluations = 0
fun boundIntReferenceReceiver(): Int {
    boundIntReferenceEvaluations++
    return 1000
}

fun box(): String {
    boundReferenceEffects = 0
    val first = makeBoundReference(boundReferenceReceiver("O"))
    val second = makeBoundReference("O")
    val prepared = inlineMakeBoundReference("O")
    val differentReceiver = makeBoundReference("X")
    val other = makeOtherBoundReference("O")
    if (boundReferenceEffects != 1) return "receiver evaluation"
    if (first != second || first != prepared) return "bound reference identity"
    if (first.hashCode() != second.hashCode() || first.hashCode() != prepared.hashCode())
        return "bound reference hash"
    if (first == differentReceiver || first == other) return "different receiver or declaration"
    if (first(boundReferenceArgument("K")) != "OK" || boundReferenceEffects != 12)
        return "first invocation"
    if (second("K") != "OK" || prepared("K") != "OK" || other("K") != "KO")
        return "repeated invocation"
    val another = makeBoundReference(boundReferenceReceiver("A"))
    if (boundReferenceEffects != 121) return "second receiver evaluation"
    if (another(boundReferenceArgument("B")) != "AB" || boundReferenceEffects != 1212)
        return "second invocation"
    val computed = makeComputedBoundReference { boundReferenceReceiver("C") }
    if (boundReferenceEffects != 12121) return "computed receiver evaluation"
    if (computed("D") != "CD" || computed("E") != "CE" || boundReferenceEffects != 12121)
        return "computed receiver invocation"
    val computedPrepared = inlineMakeComputedBoundReference { boundReferenceReceiver("F") }
    if (boundReferenceEffects != 121211) return "prepared receiver evaluation"
    if (computedPrepared("G") != "FG" || boundReferenceEffects != 121211)
        return "prepared receiver invocation"
    val intRaw = makeBoundIntReference(boundIntReferenceReceiver())
    val intPrepared = inlineMakeBoundIntReference(1000)
    val intOther = makeBoundIntReference(1001)
    if (intRaw != intPrepared || intRaw.hashCode() != intPrepared.hashCode() || intRaw == intOther)
        return "primitive receiver identity/hash"
    if (intRaw(2) != 1002 || intPrepared(3) != 1003 || intRaw(4) != 1004 ||
        boundIntReferenceEvaluations != 1)
        return "primitive receiver invocation/evaluation"
    if (boundReferenceThenLocalClass("O")("K") != "OK") return "local class after a reference"
    if (boundReferenceThenLocalFunction("O")("K") != "OK") return "local function after a reference"
    if (boundReferenceThenGenericLocalFunction("O")("K") != "OK") return "generic local function after a reference"
    if (separated(listOf("a", "b", "c"), "-") != "a-b-c" || separated(listOf(1, 2), "+") != "1+2")
        return "recursive generic local extension function"
    if (localClassUsedFromProperties("K") != "KKK!") return "local constructor capture in a property"
    if (localClassDeclaredInMember("OK") != "OK") return "local class nested in a member"
    if (namedLocalClassifier()::class.simpleName != "Named") return "local classifier name"
    if (anonymousLocalClassifier()::class.simpleName != null) return "anonymous classifier name"
    return "OK"
}

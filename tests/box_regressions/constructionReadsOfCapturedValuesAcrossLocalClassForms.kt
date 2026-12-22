class Ref(var p: String)

fun propertyReferenceDelegateInAnonymousObject(): String {
    val ref = Ref("a")
    val holder = object {
        var p by ref::p
    }
    holder.p = holder.p + "b"
    return ref.p
}

fun capturedVarWrittenFromLocalClassInit(): String {
    var count = 0
    class Counter {
        init {
            count += 1
        }

        fun bump() {
            count += 10
        }
    }
    val counter = Counter()
    counter.bump()
    return "count=$count"
}

fun nestedAnonymousObjectReadsOuterValueWhileConstructing(seed: String): String {
    val outer = object {
        val first = seed + "1"
        val nested = object {
            val second = seed + "2"
        }
    }
    return outer.first + outer.nested.second
}

fun box(): String {
    val delegated = propertyReferenceDelegateInAnonymousObject()
    if (delegated != "ab") return "delegate: $delegated"
    val counted = capturedVarWrittenFromLocalClassInit()
    if (counted != "count=11") return counted
    val nested = nestedAnonymousObjectReadsOuterValueWhileConstructing("s")
    if (nested != "s1s2") return "nested: $nested"
    return "OK"
}

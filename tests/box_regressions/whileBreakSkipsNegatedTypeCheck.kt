// FIX_KOTLINC_DEFECTS: WhileBreakPublishesFalseEdge
// A `break` leaves the loop on the value the body had, so `x !is String` being false is not a fact
// after the loop. A `continue`, a `return`, an unlabeled `break` of a nested loop, and a `break`
// in a `do`/`while` condition do not leave this loop, and the value after it is still `String`.
//
// kotlinc-native 2.4.21 still answers `(x as? String)` with the value, so `afterBreak(1)` is
// `"1"`. The defect line above makes this compilation give the JVM answer `"kept"`. An assignment,
// a branch join, a nested function, and a closure that writes the variable drop that fact: each
// of those answers `"kept"` there too.

fun lengthAfterContinue(x: Any): Int {
    while (x !is String) {
        continue
    }
    return x.length
}

fun lengthAfterInnerBreak(x: Any): Int {
    while (x !is String) {
        while (false) break
        return 0
    }
    return x.length
}

fun lengthAfterReturn(x: Any): Int {
    while (x !is String) {
        return 0
    }
    return x.length
}

fun lengthAfterDoCondition(x: Any): Int {
    while (x !is String) {
        do {
        } while (break)
        return 0
    }
    return x.length
}

fun afterBreak(x: Any): String {
    while (x !is String) break
    return (x as? String) ?: "kept"
}

fun afterReassign(x: Any): String {
    var y = x
    while (y !is String) break
    y = 2
    return (y as? String) ?: "kept"
}

fun afterJoin(x: Any): String {
    var y = x
    if (y == x) {
        while (y !is String) break
    }
    return (y as? String) ?: "kept"
}

fun afterInner(x: Any): String {
    while (x !is String) break
    fun inner(): String = (x as? String) ?: "kept"
    return inner()
}

fun afterClosure(x: Any): String {
    var y: Any = x
    while (y !is String) break
    val g = { y = 2 }
    g()
    return (y as? String) ?: "kept"
}

fun box(): String {
    if (lengthAfterContinue("ab") != 2) return "continue"
    if (lengthAfterInnerBreak("ab") != 2) return "inner"
    if (lengthAfterInnerBreak(1) != 0) return "inner-other"
    if (lengthAfterReturn("ab") != 2) return "return"
    if (lengthAfterReturn(1) != 0) return "return-other"
    if (lengthAfterDoCondition("ab") != 2) return "do"
    if (lengthAfterDoCondition(1) != 0) return "do-other"
    if (afterReassign(1) != "kept") return "reassign"
    if (afterJoin(1) != "kept") return "join"
    if (afterInner(1) != "kept") return "inner-fun"
    if (afterClosure(1) != "kept") return "closure"
    if (afterBreak(1) != "kept") return "break-other"
    if (afterBreak("hi") != "hi") return "break-string"
    return "OK"
}

// A `break` leaves the loop on the value the body had, so `x !is String` being false is not a fact
// after the loop. A `continue`, a `return`, an unlabeled `break` of a nested loop, and a `break`
// in a `do`/`while` condition do not leave this loop, and the value after it is still `String`.
//
// kotlinc-native 2.4.21 smart-casts the subject of `while (x !is String) break` to `String` even
// when the loop exits through `break`, so an `Int` answers `"1"` from `(x as? String)`. kotlinc
// on the JVM answers `"kept"`. That JVM result is pinned beside the diagnostics. This program
// asserts only the answers both compilers give.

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

fun box(): String {
    if (lengthAfterContinue("ab") != 2) return "continue"
    if (lengthAfterInnerBreak("ab") != 2) return "inner"
    if (lengthAfterInnerBreak(1) != 0) return "inner-other"
    if (lengthAfterReturn("ab") != 2) return "return"
    if (lengthAfterReturn(1) != 0) return "return-other"
    if (lengthAfterDoCondition("ab") != 2) return "do"
    if (lengthAfterDoCondition(1) != 0) return "do-other"
    if (afterBreak("hi") != "hi") return "break-string"
    return "OK"
}

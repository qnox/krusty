fun dynamicStep(): Int = 2

fun box(): String {
    var sum = 0
    for (i in 1..8 step dynamicStep()) {
        sum += i
    }
    if (sum != 16) return "fail1: $sum"

    var rev = 0
    for (i in ((1..8).reversed() step 2).reversed()) {
        rev += i
    }
    if (rev != 20) return "fail2: $rev"

    var longRev = 0L
    for (i in (8L downTo 1L step 2L).reversed()) {
        longRev += i
    }
    if (longRev != 20L) return "fail3: $longRev"

    var nested = 0
    for (i in 8 downTo 1 step 2 step 2) {
        nested += i
    }
    if (nested != 20) return "fail4: $nested"

    var stepOne = 0
    for (i in 8 downTo 1 step 2 step 1) {
        stepOne += i
    }
    if (stepOne != 35) return "fail5: $stepOne"

    var uintSum = 0u
    for (i in 1u..5u step 2 step 1) {
        uintSum += i
    }
    if (uintSum != 15u) return "fail6: $uintSum"

    var mixedUp = 0L
    for (i in 1L..7 step 2) {
        mixedUp += i
    }
    if (mixedUp != 16L) return "fail7: $mixedUp"

    var mixedDown = 0L
    for (i in 7 downTo 1L step 2) {
        mixedDown += i
    }
    if (mixedDown != 16L) return "fail8: $mixedDown"

    var maxBound = 0L
    for (i in 1L..Int.MAX_VALUE) {
        maxBound = i
        break
    }
    if (maxBound != 1L) return "fail9: $maxBound"

    var negErr = ""
    try {
        for (i in 7 downTo 1 step -1) {}
    } catch (e: IllegalArgumentException) {
        negErr = e.message ?: ""
    }
    if (negErr != "Step must be positive, was: -1.") return "fail10: $negErr"

    var zeroErr = ""
    try {
        for (i in 1..7 step 0) {}
    } catch (e: IllegalArgumentException) {
        zeroErr = e.message ?: ""
    }
    if (zeroErr != "Step must be positive, was: 0.") return "fail11: $zeroErr"

    return "OK"
}

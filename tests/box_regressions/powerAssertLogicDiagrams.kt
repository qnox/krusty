// WITH_POWER_ASSERT
// FUNCTION: kotlin.require
// WITH_STDLIB

fun leftHolds(a: Int, b: Int) {
    require(a == 1 && b == 1)
}

fun leftFails(a: Int, b: Int) {
    require(a == 2 && b == 1)
}

fun neither(a: Int, b: Int) {
    require(a == 2 || b == 1)
}

fun chain(a: Int, b: Int) {
    require(a == 1 && b == 2 && a == b)
}

fun grouped(a: Int, b: Int) {
    require((a == 2 || b == 2) && b == 1)
}

fun box(): String {
    try {
        leftHolds(1, 2)
        return "FAIL leftHolds: no failure"
    } catch (e: IllegalArgumentException) {
        if ("${e.message}" != "\nrequire(a == 1 && b == 1)\n        | |       | |\n        | |       | false\n        | |       2\n        | true\n        1\n") return "FAIL leftHolds: ${e.message}"
    }
    try {
        leftFails(1, 2)
        return "FAIL leftFails: no failure"
    } catch (e: IllegalArgumentException) {
        if ("${e.message}" != "\nrequire(a == 2 && b == 1)\n        | |\n        | false\n        1\n") return "FAIL leftFails: ${e.message}"
    }
    try {
        neither(1, 2)
        return "FAIL neither: no failure"
    } catch (e: IllegalArgumentException) {
        if ("${e.message}" != "\nrequire(a == 2 || b == 1)\n        | |       | |\n        | |       | false\n        | |       2\n        | false\n        1\n") return "FAIL neither: ${e.message}"
    }
    try {
        chain(1, 2)
        return "FAIL chain: no failure"
    } catch (e: IllegalArgumentException) {
        if ("${e.message}" != "\nrequire(a == 1 && b == 2 && a == b)\n        | |       | |       | |  |\n        | |       | |       | |  2\n        | |       | |       | false\n        | |       | |       1\n        | |       | true\n        | |       2\n        | true\n        1\n") return "FAIL chain: ${e.message}"
    }
    try {
        grouped(1, 2)
        return "FAIL grouped: no failure"
    } catch (e: IllegalArgumentException) {
        if ("${e.message}" != "\nrequire((a == 2 || b == 2) && b == 1)\n         | |       | |        | |\n         | |       | |        | false\n         | |       | |        2\n         | |       | true\n         | |       2\n         | false\n         1\n") return "FAIL grouped: ${e.message}"
    }
    return "OK"
}

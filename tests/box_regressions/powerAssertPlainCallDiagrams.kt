// WITH_POWER_ASSERT
// FUNCTION: kotlin.require
// WITH_STDLIB
fun identity(x: Int) = x

fun equality(a: Int, b: Int) {
    require(a == b)
}

fun comparison(a: Int, b: Int) {
    require(identity(a) > identity(b))
}

fun inequality(a: Int) {
    require(a != 1)
}

fun negation(a: Int) {
    require(!(a == 1))
}

fun arithmetic(a: Int, b: Int) {
    require(a == a + b * 2)
}

fun template(a: Int, name: String) {
    require("x${a}y" == name)
}

fun property(text: String) {
    require(text.length == 4)
}

fun unary(a: Int, b: Int) {
    require(-a == b)
}

fun multiline(a: Int, b: Int) {
    require(
        a ==
            b)
}

fun underEquality(a: Int, b: Int) {
    require((a != b) == false)
}

fun parenthesized(a: Int, b: Int) {
    require((a) /* == */ == b)
}

fun commented(a: Int) {
    require(a /* + /* nested */ + */ + 1 == 3)
}

fun literal(a: Int) {
    require(false)
}

fun box(): String {
    try {
        equality(1, 2)
        return "FAIL equality: no failure"
    } catch (e: IllegalArgumentException) {
        if ("${e.message}" != "\nrequire(a == b)\n        | |  |\n        | |  2\n        | false\n        1\n") return "FAIL equality: ${e.message}"
    }
    try {
        comparison(1, 2)
        return "FAIL comparison: no failure"
    } catch (e: IllegalArgumentException) {
        if ("${e.message}" != "\nrequire(identity(a) > identity(b))\n        |        |  | |        |\n        |        |  | |        2\n        |        |  | 2\n        |        |  false\n        |        1\n        1\n") return "FAIL comparison: ${e.message}"
    }
    try {
        inequality(1)
        return "FAIL inequality: no failure"
    } catch (e: IllegalArgumentException) {
        if ("${e.message}" != "\nrequire(a != 1)\n        | |\n        | false\n        1\n") return "FAIL inequality: ${e.message}"
    }
    try {
        negation(1)
        return "FAIL negation: no failure"
    } catch (e: IllegalArgumentException) {
        if ("${e.message}" != "\nrequire(!(a == 1))\n        | | |\n        | | true\n        | 1\n        false\n") return "FAIL negation: ${e.message}"
    }
    try {
        arithmetic(1, 2)
        return "FAIL arithmetic: no failure"
    } catch (e: IllegalArgumentException) {
        if ("${e.message}" != "\nrequire(a == a + b * 2)\n        | |  | | | |\n        | |  | | | 4\n        | |  | | 2\n        | |  | 5\n        | |  1\n        | false\n        1\n") return "FAIL arithmetic: ${e.message}"
    }
    try {
        template(1, "abc")
        return "FAIL template: no failure"
    } catch (e: IllegalArgumentException) {
        if ("${e.message}" != "\nrequire(\"x\${a}y\" == name)\n        |   |    |  |\n        |   |    |  abc\n        |   |    false\n        |   1\n        x1y\n") return "FAIL template: ${e.message}"
    }
    try {
        property("2")
        return "FAIL property: no failure"
    } catch (e: IllegalArgumentException) {
        if ("${e.message}" != "\nrequire(text.length == 4)\n        |    |      |\n        |    |      false\n        |    1\n        2\n") return "FAIL property: ${e.message}"
    }
    try {
        unary(1, 2)
        return "FAIL unary: no failure"
    } catch (e: IllegalArgumentException) {
        if ("${e.message}" != "\nrequire(-a == b)\n        || |  |\n        || |  2\n        || false\n        |1\n        -1\n") return "FAIL unary: ${e.message}"
    }
    try {
        multiline(1, 2)
        return "FAIL multiline: no failure"
    } catch (e: IllegalArgumentException) {
        if ("${e.message}" != "\nrequire(\n    a ==\n    | |\n    | false\n    1\n\n        b)\n        |\n        2\n") return "FAIL multiline: ${e.message}"
    }
    try {
        underEquality(1, 2)
        return "FAIL underEquality: no failure"
    } catch (e: IllegalArgumentException) {
        if ("${e.message}" != "\nrequire((a != b) == false)\n         | |  |  |\n         | |  |  false\n         | |  2\n         | true\n         1\n") return "FAIL underEquality: ${e.message}"
    }
    try {
        parenthesized(1, 2)
        return "FAIL parenthesized: no failure"
    } catch (e: IllegalArgumentException) {
        if ("${e.message}" != "\nrequire((a) /* == */ == b)\n         |           |  |\n         |           |  2\n         |           false\n         1\n") return "FAIL parenthesized: ${e.message}"
    }
    try {
        commented(1)
        return "FAIL commented: no failure"
    } catch (e: IllegalArgumentException) {
        if ("${e.message}" != "\nrequire(a /* + /* nested */ + */ + 1 == 3)\n        |                        |   |\n        |                        |   false\n        |                        2\n        1\n") return "FAIL commented: ${e.message}"
    }
    try {
        literal(1)
        return "FAIL literal: no failure"
    } catch (e: IllegalArgumentException) {
        if ("${e.message}" != "Failed requirement.") return "FAIL literal: ${e.message}"
    }
    return "OK"
}

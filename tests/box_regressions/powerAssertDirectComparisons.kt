// WITH_POWER_ASSERT
// WITH_STDLIB
// BUILT_IN_PLUGINS
class V(val n: Int) : Comparable<V> {
    override fun compareTo(other: V): Int = n - other.n
    override fun toString(): String = "V$n"
}

fun less(d: Double, limit: Double, f: Float, l: Long, x: Int, v: V, w: V, c: Char, s: String): String {
    try {
        require(d < 1.5)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun atLeast(d: Double, limit: Double, f: Float, l: Long, x: Int, v: V, w: V, c: Char, s: String): String {
    try {
        require(d >= limit)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun floats(d: Double, limit: Double, f: Float, l: Long, x: Int, v: V, w: V, c: Char, s: String): String {
    try {
        require(f > 9.0f)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun longs(d: Double, limit: Double, f: Float, l: Long, x: Int, v: V, w: V, c: Char, s: String): String {
    try {
        require(l <= 3L)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun explicit(d: Double, limit: Double, f: Float, l: Long, x: Int, v: V, w: V, c: Char, s: String): String {
    try {
        require(x.compareTo(3) < 0)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun objects(d: Double, limit: Double, f: Float, l: Long, x: Int, v: V, w: V, c: Char, s: String): String {
    try {
        require(v < w)
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun chars(d: Double, limit: Double, f: Float, l: Long, x: Int, v: V, w: V, c: Char, s: String): String {
    try {
        require(c > 'z')
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun strings(d: Double, limit: Double, f: Float, l: Long, x: Int, v: V, w: V, c: Char, s: String): String {
    try {
        require(s < "a")
    } catch (e: IllegalArgumentException) {
        return "${e.message}"
    }
    return "passed"
}

fun box(): String {
    val lessMessage = less(2.5, 7.0, 2.0f, 20L, 20, V(2), V(1), 'a', "b")
    if (lessMessage != "\nrequire(d < 1.5)\n        | |\n        | false\n        2.5\n") return "less: $lessMessage"
    val atLeastMessage = atLeast(2.5, 7.0, 2.0f, 20L, 20, V(2), V(1), 'a', "b")
    if (atLeastMessage != "\nrequire(d >= limit)\n        | |  |\n        | |  7.0\n        | false\n        2.5\n") return "atLeast: $atLeastMessage"
    val floatsMessage = floats(2.5, 7.0, 2.0f, 20L, 20, V(2), V(1), 'a', "b")
    if (floatsMessage != "\nrequire(f > 9.0f)\n        | |\n        | false\n        2.0\n") return "floats: $floatsMessage"
    val longsMessage = longs(2.5, 7.0, 2.0f, 20L, 20, V(2), V(1), 'a', "b")
    if (longsMessage != "\nrequire(l <= 3L)\n        | |\n        | false\n        20\n") return "longs: $longsMessage"
    val explicitMessage = explicit(2.5, 7.0, 2.0f, 20L, 20, V(2), V(1), 'a', "b")
    if (explicitMessage != "\nrequire(x.compareTo(3) < 0)\n        | |            |\n        | |            false\n        | 1\n        20\n") return "explicit: $explicitMessage"
    val objectsMessage = objects(2.5, 7.0, 2.0f, 20L, 20, V(2), V(1), 'a', "b")
    if (objectsMessage != "\nrequire(v < w)\n        | | |\n        | | V1\n        | false\n        V2\n") return "objects: $objectsMessage"
    val charsMessage = chars(2.5, 7.0, 2.0f, 20L, 20, V(2), V(1), 'a', "b")
    if (charsMessage != "\nrequire(c > 'z')\n        | |\n        | false\n        a\n") return "chars: $charsMessage"
    val stringsMessage = strings(2.5, 7.0, 2.0f, 20L, 20, V(2), V(1), 'a', "b")
    if (stringsMessage != "\nrequire(s < \"a\")\n        | |\n        | false\n        b\n") return "strings: $stringsMessage"
    return "OK"
}

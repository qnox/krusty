// WITH_STDLIB
// A `try` hands on what every edge that completes proved: the body alone before a finalizer or
// beside catches that leave, or the body and each catch together.
open class B

class M : B() {
    val c = "c"
}

fun finalized(b: B): String {
    try {
        b as M
    } finally {
    }
    return b.c
}

fun catchLeaves(b: B): String {
    try {
        b as M
    } catch (e: Exception) {
        return "caught"
    }
    return b.c
}

fun bothEdges(b: B): String {
    try {
        b as M
    } catch (e: Exception) {
        b as M
    }
    return b.c
}

fun inFinalizer(b: B): String {
    try {
    } finally {
        b as M
    }
    return b.c
}

fun variable(b: B): String {
    var x: B = b
    try {
        x as M
    } finally {
    }
    return x.c
}

fun box(): String {
    val m = M()
    val result = finalized(m) + catchLeaves(m) + bothEdges(m) + inFinalizer(m) + variable(m)
    return if (result == "ccccc" && catchLeaves(B()) == "caught") "OK" else result
}

fun size(p: String?, q: String?): Int {
    var x = p
    if (x != null) {
        x = q
        x!!
        return x.length
    }
    return 0
}

fun box(): String = if (size("a", "abc") == 3) "OK" else "wrong size"

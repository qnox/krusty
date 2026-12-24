fun box(): String {
    var s = 4294967295u
    s /= 2u
    return if (s == 2147483647u) "OK" else "unsigned division"
}

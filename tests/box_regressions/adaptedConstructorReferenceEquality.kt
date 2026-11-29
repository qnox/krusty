class C(val x: String = "")

fun box(): String {
    val plain: (String) -> C = ::C
    val adapted: () -> C = ::C
    val again: () -> C = ::C
    if ((plain as Any) == (adapted as Any)) return "an adapted reference equals the plain one"
    if ((adapted as Any) != (again as Any)) return "two references adapted alike differ"
    return "OK"
}

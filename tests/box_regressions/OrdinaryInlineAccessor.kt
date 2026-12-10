var backing = "before"
inline var value: String
    get() = backing
    set(new) {
        backing = new
    }
fun box(): String {
    value = "OK"
    return value
}

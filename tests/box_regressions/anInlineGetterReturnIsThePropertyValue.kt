inline val String.head: String
    get() {
        if (isEmpty()) return "empty"
        return "OK"
    }
fun box(): String = if ("a".head == "OK" && "".head == "empty") "OK" else "fail"

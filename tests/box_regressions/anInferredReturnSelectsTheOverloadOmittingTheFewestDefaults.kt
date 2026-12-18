fun mk(id: String = "", source: Any? = null): String = "two"
fun mk(source: Any? = null): String = "one"
fun n() = mk()
fun box(): String = if (n() == "one") "OK" else n()

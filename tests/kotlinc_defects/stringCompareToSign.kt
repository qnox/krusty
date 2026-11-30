fun text(value: String): String = value

fun box(): String = "${text("a").compareTo(text("abc"))} ${text("d").compareTo(text("a"))}"

class Registry {
    val log = StringBuilder()
}

class Widget(val a: Int, val b: Int)

fun Registry.Widget(a: Int): Widget = Widget(a, a)

fun <R> Registry.single(create: () -> R, sample: R) {
    log.append("0;")
}

fun <R, T1> Registry.single(create: (T1) -> R, sample: R) {
    log.append("1;")
}

fun Registry.register(): String {
    single(::Widget, Widget(1, 2))
    return log.toString()
}

fun box(): String {
    val result = Registry().register()
    return if (result == "1;") "OK" else result
}

class Bean<T>(val made: T) {
    var tag = ""
    fun bind(value: String) { tag = value }
}

class Registry {
    val log = StringBuilder()
}

class ClassA

class ClassB(val a: ClassA)

fun <R> Registry.single(create: () -> R, options: Bean<R>.() -> Unit) {
    val bean = Bean(create())
    bean.options()
    log.append("0:").append(bean.tag).append(';')
}

fun <R, T1> Registry.single(create: (T1) -> R, options: Bean<R>.() -> Unit) {
    log.append("1;")
}

fun Registry.register(): String {
    single(::ClassA) { bind("a") }
    single(::ClassA, { bind("b") })
    single(::ClassB) { bind("c") }
    return log.toString()
}

fun box(): String {
    val result = Registry().register()
    return if (result == "0:a;0:b;1;") "OK" else result
}

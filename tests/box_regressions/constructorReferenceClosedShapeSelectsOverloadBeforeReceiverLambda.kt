class Bean<T> {
    var tag = ""
}

class Module {
    var log = ""
}

class Dependency

class Service

class Consumer(val dependency: Dependency)

fun <T> Bean<out T>.mark(label: String) {
    tag = label
}

fun Module.makeService(constructor: () -> Service, options: Bean<Service>.() -> Unit) {
    val bean = Bean<Service>()
    bean.options()
    log += "zero:" + bean.tag + ";"
}

fun Module.makeService(constructor: (Dependency) -> Service, options: Bean<Service>.() -> Unit) {
    val bean = Bean<Service>()
    bean.options()
    log += "one:" + bean.tag + ";"
}

fun build(block: Module.() -> Unit): String {
    val module = Module()
    module.block()
    return module.log
}

fun box(): String {
    val log = build {
        makeService(::Service) { mark("service") }
    }
    return if (log == "zero:service;") "OK" else "fail: $log"
}

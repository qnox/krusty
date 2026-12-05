// An expression-bodied function whose lambda ends in a call to an overloaded generic function, with
// a constructor reference as the argument, has the inferred result of its outer call. The
// candidates disagree on the reference's expected shape, so the reference is typed by itself.
class Module
class Box<R>(val value: R)
class Holder(val module: Module)
class A1
class A2(val a: A1)

fun holder(init: Module.() -> Unit): Holder {
    val module = Module()
    module.init()
    return Holder(module)
}

fun <R> Module.single(constructor: () -> R): Box<R> = Box(constructor())
fun <R, T> Module.single(constructor: (T) -> R): Box<R> = Box(constructor(null as T))

fun <R> top(constructor: () -> R): Box<R> = Box(constructor())
fun <R, T> top(constructor: (T) -> R): Box<R> = Box(constructor(null as T))

fun viaReceiver() = holder { single(::A1) }
fun viaTopLevel() = top(::A1)
fun nestedTopLevel() = holder { top(::A1) }
fun viaQualified(module: Module) = module.single(::A1)

fun box(): String {
    val first: Holder = viaReceiver()
    val second: Box<A1> = viaTopLevel()
    val third: Holder = nestedTopLevel()
    val fourth: Box<A1> = viaQualified(Module())
    return if (first.module != null && second.value != null && third.module != null && fourth.value != null) "OK" else "fail"
}

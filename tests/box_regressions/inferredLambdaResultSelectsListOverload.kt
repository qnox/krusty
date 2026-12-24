// The inferred result of `perf()` depends on an overloaded generic call with a callable-reference
// argument; it must still select between a vararg and a list overload instead of being ambiguous.
class Module
class Box<R>
class LazyModule : Lazy<Module> by lazyOf(Module())
class A1

fun lazyModule(init: Module.() -> Unit): LazyModule = LazyModule()
fun <R> Module.singleOf(constructor: () -> R): Box<R> = Box()
fun <R, T> Module.singleOf(constructor: (T) -> R): Box<R> = Box()
fun perf() = lazyModule { singleOf(::A1) }
fun use(vararg modules: Lazy<Module>): String = "vararg"
fun use(modules: List<Lazy<Module>>): String = "list"

fun box(): String = if (use(perf()) == "vararg" && use(listOf(perf())) == "list") "OK" else "fail"

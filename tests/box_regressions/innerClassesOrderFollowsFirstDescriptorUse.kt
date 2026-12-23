// A nested class that the code names only in a callee's descriptor is listed in InnerClasses in the
// order the code first reaches it, not in the order the properties are declared.
interface A { fun a(): Int }
interface B { fun b(): Int }
interface C { fun c(): Int }
interface Task { fun run() }

class Sum(val a: A, val b: B, val c: C) { fun total() = a.a() + b.b() * 10 + c.c() * 100 }

class Holder {
    private val second = object : B { override fun b() = 2 }
    private val first = object : A { override fun a() = 1 }
    private val third = object : C { override fun c() = 3 }

    var result = 0

    fun run(): Int {
        val task = object : Task {
            override fun run() {
                result = Sum(a = first, b = second, c = third).total()
            }
        }
        task.run()
        return result
    }
}

fun box(): String {
    val total = Holder().run()
    return if (total == 321) "OK" else "total $total"
}

interface Shape

class Circle(val points: List<String>) : Shape

class Holder(val shape: Shape)

fun viaProperty(holder: Holder): Int {
    if (holder.shape is Circle) {
        val copy = holder.shape
        return copy.points.size
    }
    return -1
}

fun viaLocal(holder: Holder): Int {
    val shape = holder.shape
    if (shape is Circle) {
        val copy = shape
        return copy.points.size
    }
    return -1
}

fun inObject(shape: Shape): Int {
    if (shape !is Circle) return -1
    val copy = shape
    val reader = object { fun size() = copy.points.size }
    return reader.size()
}

fun castInObject(shape: Shape): Int {
    if (shape !is Circle) return -1
    val copy = shape
    val reader = object { fun size() = (copy as Circle).points.size }
    return reader.size()
}

fun inLambda(shape: Shape): Int {
    if (shape !is Circle) return -1
    val copy = shape
    val reader = { copy.points.size }
    return reader()
}

interface Source<T>

class Names(val names: List<String>) : Source<String>

fun <T> genericBaseInObject(source: Source<T>): Int {
    if (source !is Names) return -1
    val copy = source
    val reader = object { fun size() = copy.names.size }
    return reader.size()
}

open class P

class Q(val n: Int) : P()

fun initializerInObject(s: P): Any? {
    if (s !is Q) return 1
    val w = s
    return object { val i = w.n }.i
}

fun initializerInLocalClass(s: P): Any? {
    if (s !is Q) return 1
    val w = s
    class L { val z = w.n }
    return L().z
}

fun initBlockInObject(s: P): Int {
    if (s !is Q) return 1
    val w = s
    var seen = 0
    object { init { seen = w.n } }
    return seen
}

fun initializerAndMemberInObject(s: P): Int {
    if (s !is Q) return 1
    val w = s
    val o = object {
        val i = w.n
        fun m() = w.n + i
    }
    return o.m()
}

fun genericInitializerInObject(source: Source<*>): Int {
    if (source !is Names) return -1
    val copy = source
    return object { val size = copy.names.size }.size
}

fun box(): String {
    val circle = Holder(Circle(listOf("a", "b")))
    if (viaProperty(circle) != 2) return "Fail property"
    if (viaLocal(circle) != 2) return "Fail local"
    if (viaProperty(Holder(object : Shape {})) != -1) return "Fail property else"
    if (viaLocal(Holder(object : Shape {})) != -1) return "Fail local else"
    if (inObject(Circle(listOf("a"))) != 1) return "Fail object capture"
    if (castInObject(Circle(listOf("a", "b", "c"))) != 3) return "Fail cast in object capture"
    if (inLambda(Circle(listOf("a", "b"))) != 2) return "Fail lambda capture"
    if (genericBaseInObject(Names(listOf("a", "b"))) != 2) return "Fail generic base capture"
    if (initializerInObject(Q(4)) != 4) return "Fail initializer in object"
    if (initializerInLocalClass(Q(5)) != 5) return "Fail initializer in local class"
    if (initBlockInObject(Q(6)) != 6) return "Fail init block in object"
    if (initializerAndMemberInObject(Q(3)) != 6) return "Fail initializer and member in object"
    if (genericInitializerInObject(Names(listOf("a", "b"))) != 2) return "Fail generic initializer in object"
    return "OK"
}

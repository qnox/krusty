// WITH_STDLIB
// A member of a generic type called with a `Unit` argument for its type parameter: the argument is
// the `Unit` instance, whether it is an expression that leaves a value behind or a call that leaves
// none, and the member is called.

var evaluated = 0

fun effect() {
    evaluated++
}

fun <T> identity(value: T): T = value

class UnitOrder : Comparable<Unit> {
    var compared = 0

    override fun compareTo(other: Unit): Int {
        compared++
        return 7
    }
}

fun box(): String {
    val list = mutableListOf<Unit>()
    val added = list.add(effect())
    list.add(identity(Unit))
    list.add(0, effect())
    if (!added || list.size != 3) return "fail add: $added ${list.size}"
    if (list.set(0, effect()) != Unit) return "fail set"
    if (!list.contains(effect()) || list.indexOf(identity(Unit)) != 0) return "fail search"
    if (!list.remove(effect()) || list.size != 2) return "fail remove: ${list.size}"

    val set = mutableSetOf<Unit>()
    if (!set.add(effect()) || set.add(identity(Unit)) || set.size != 1) return "fail set add"

    val map = mutableMapOf<Unit, Unit>()
    val previous = map.put(effect(), effect())
    if (previous != null || map.size != 1) return "fail put: $previous ${map.size}"
    if (!map.containsKey(effect()) || !map.containsValue(effect())) return "fail map search"

    val deque = ArrayDeque<Unit>()
    deque.addLast(effect())
    deque.addFirst(identity(Unit))
    if (deque.size != 2) return "fail deque: ${deque.size}"

    val order = UnitOrder()
    val comparable: Comparable<Unit> = order
    if (comparable.compareTo(effect()) != 7 || order.compareTo(effect()) != 7 || order.compared != 2) {
        return "fail compare: ${order.compared}"
    }

    return if (evaluated == 13) "OK" else "fail evaluated: $evaluated"
}

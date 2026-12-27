// `KType.arguments` of a `typeOf` type: star, `in`, `out` and invariant projections, nested and
// nullable arguments, and a class whose parameter has a recursive bound.
import kotlin.reflect.KTypeProjection
import kotlin.reflect.KVariance
import kotlin.reflect.typeOf

class Rec<T : Comparable<T>>
class Pair2<A, B>

fun box(): String {
    if (typeOf<String>().arguments.isNotEmpty()) return "fail: String has arguments"

    val star = typeOf<List<*>>().arguments
    if (star.size != 1 || star[0] != KTypeProjection.STAR || star[0].type != null) return "fail: star $star"

    val inProjected = typeOf<MutableList<in String>>().arguments.single()
    if (inProjected.variance != KVariance.IN || inProjected.type != typeOf<String>()) return "fail: in $inProjected"

    val outProjected = typeOf<MutableList<out String>>().arguments.single()
    if (outProjected.variance != KVariance.OUT || outProjected.type != typeOf<String>()) return "fail: out $outProjected"

    val invariant = typeOf<MutableList<String>>().arguments.single()
    if (invariant.variance != KVariance.INVARIANT || invariant != KTypeProjection.invariant(typeOf<String>())) {
        return "fail: invariant $invariant"
    }

    val map = typeOf<Map<String, List<Int?>>>().arguments
    if (map.size != 2 || map[0].type != typeOf<String>()) return "fail: map $map"
    val value = map[1].type ?: return "fail: map value"
    val element = value.arguments.single().type ?: return "fail: list element"
    if (!element.isMarkedNullable || element != typeOf<Int?>()) return "fail: nullable argument $element"
    if (value.arguments.single().variance != KVariance.INVARIANT) return "fail: element variance"

    val pair = typeOf<Pair2<Int?, Rec<String>?>>()
    if (!pair.arguments[0].type!!.isMarkedNullable) return "fail: first nullable"
    val rec = pair.arguments[1].type!!
    if (!rec.isMarkedNullable || rec.arguments.single().type != typeOf<String>()) return "fail: rec $rec"
    if (typeOf<Rec<*>>().arguments.single() != KTypeProjection.STAR) return "fail: recursive star"

    if (typeOf<Array<Int>>().arguments.single().type != typeOf<Int>()) return "fail: array element"
    return "OK"
}

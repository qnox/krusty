// WITH_STDLIB
// A supertype list that names `kotlin.Any`, directly or through a typealias, records it in
// `@Metadata` with the alias as its abbreviation, beside the interfaces and in their order.
typealias Base = Any
typealias Spelled = Base

interface Named
typealias Alias = Named

class Direct : Any(), Named
class Generic<T> : Any(), Named
class AliasedGeneric<T> : Base(), Named
class Listed : Named, Base()
class Chained : Spelled()
class Both : Base(), Alias
interface Widened : Base

object Single : Base()

fun box(): String {
    val anonymous = object : Base() {}
    val all: List<Any> = listOf(
        Direct(),
        Generic<Int>(),
        AliasedGeneric<Int>(),
        Listed(),
        Chained(),
        Both(),
        Single,
        anonymous,
    )
    return if (all.size == 8) "OK" else "${all.size}"
}

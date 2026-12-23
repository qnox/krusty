OPTIONAL_JVM_INLINE_ANNOTATION value class Name(val value: String) : Comparable<Name> {
    override fun compareTo(other: Name): Int = value.compareTo(other.value)
}

OPTIONAL_JVM_INLINE_ANNOTATION value class OuterName(val inner: Name) : Comparable<OuterName> {
    override fun compareTo(other: OuterName): Int = inner.compareTo(other.inner)
}

OPTIONAL_JVM_INLINE_ANNOTATION value class OptName(val value: String?) : Comparable<OptName> {
    override fun compareTo(other: OptName): Int {
        if (value == null && other.value == null) return 0
        if (value == null) return -1
        if (other.value == null) return 1
        return value.compareTo(other.value)
    }
}

OPTIONAL_JVM_INLINE_ANNOTATION value class Id(val value: Int) : Comparable<Id> {
    override fun compareTo(other: Id): Int = value.compareTo(other.value)
}

OPTIONAL_JVM_INLINE_ANNOTATION value class BigId(val value: Long) : Comparable<BigId> {
    override fun compareTo(other: BigId): Int = value.compareTo(other.value)
}

class Scope(val items: List<Item>) {
    fun sortedNamesJoined(): String =
        items.sortedBy { it.name }.joinToString(",") { it.name.value }
}

data class Item(
    val name: Name,
    val outer: OuterName,
    val optName: OptName,
    val id: Id,
    val bigId: BigId,
    val u: UInt,
    val ok: Boolean,
)

fun box(): String {
    val items = listOf(
        Item(Name("c"), OuterName(Name("c")), OptName("b"), Id(3), BigId(30L), 3u, false),
        Item(Name("a"), OuterName(Name("a")), OptName(null), Id(1), BigId(10L), 1u, true),
        Item(Name("b"), OuterName(Name("b")), OptName("a"), Id(2), BigId(20L), 2u, true),
    )

    val byName = items.sortedBy { it.name }.joinToString(",") { it.name.value }
    if (byName != "a,b,c") return "FAIL byName: $byName"

    val byNullableName = items.sortedBy { if (it.ok) it.name else null }.joinToString(",") { it.name.value }
    if (byNullableName != "c,a,b") return "FAIL byNullableName: $byNullableName"

    val byOuter = items.sortedBy { it.outer }.joinToString(",") { it.outer.inner.value }
    if (byOuter != "a,b,c") return "FAIL byOuter: $byOuter"

    val byOptName = items.sortedBy { it.optName }.joinToString(",") { it.optName.value ?: "N" }
    if (byOptName != "N,a,b") return "FAIL byOptName: $byOptName"

    val byNullableOptName = items.sortedBy { if (it.ok) it.optName else null }
        .joinToString(",") { if (it.ok) it.optName.value ?: "N" else "NULL" }
    if (byNullableOptName != "NULL,N,a") return "FAIL byNullableOptName: $byNullableOptName"

    val byId = items.sortedBy { it.id }.joinToString(",") { it.id.value.toString() }
    if (byId != "1,2,3") return "FAIL byId: $byId"

    val byNullableId = items.sortedBy { if (it.ok) it.id else null }.joinToString(",") { it.id.value.toString() }
    if (byNullableId != "3,1,2") return "FAIL byNullableId: $byNullableId"

    val byBigId = items.sortedBy { it.bigId }.joinToString(",") { it.bigId.value.toString() }
    if (byBigId != "10,20,30") return "FAIL byBigId: $byBigId"

    val byUInt = items.sortedBy { it.u }.joinToString(",") { it.u.toString() }
    if (byUInt != "1,2,3") return "FAIL byUInt: $byUInt"

    val byNullableUInt = items.sortedBy { if (it.ok) it.u else null }.joinToString(",") { it.u.toString() }
    if (byNullableUInt != "3,1,2") return "FAIL byNullableUInt: $byNullableUInt"

    val scopeSorted = Scope(items).sortedNamesJoined()
    if (scopeSorted != "a,b,c") return "FAIL scopeSorted: $scopeSorted"

    val nullableNames: List<Name?> = listOf(Name("x"), null, Name("y"))
    val mappedNames = nullableNames.map { it?.value ?: "none" }.joinToString(",")
    if (mappedNames != "x,none,y") return "FAIL mappedNames: $mappedNames"

    val notNullNames = nullableNames.mapNotNull { it }.joinToString(",") { it.value }
    if (notNullNames != "x,y") return "FAIL notNullNames: $notNullNames"

    val nullableOptNames: List<OptName?> = listOf(OptName("x"), OptName(null), null, OptName("y"))
    val mappedOptNames = nullableOptNames.map {
        if (it == null) "NULL" else (it.value ?: "N")
    }.joinToString(",")
    if (mappedOptNames != "x,N,NULL,y") return "FAIL mappedOptNames: $mappedOptNames"

    val notNullOptNames = nullableOptNames.mapNotNull { it }.joinToString(",") { it.value ?: "N" }
    if (notNullOptNames != "x,N,y") return "FAIL notNullOptNames: $notNullOptNames"

    val nullableIds: List<Id?> = listOf(Id(5), null, Id(7))
    val mappedIds = nullableIds.map { it?.value ?: -1 }.joinToString(",")
    if (mappedIds != "5,-1,7") return "FAIL mappedIds: $mappedIds"

    val nullableUInts: List<UInt?> = listOf(5u, null, 7u)
    val mappedUInts = nullableUInts.map { it?.toInt() ?: -1 }.joinToString(",")
    if (mappedUInts != "5,-1,7") return "FAIL mappedUInts: $mappedUInts"

    return "OK"
}

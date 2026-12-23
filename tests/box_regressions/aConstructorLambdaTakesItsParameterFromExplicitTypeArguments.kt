// FILE: Store.kt
package repro
class Wrapper<T>(val name: String)
class Store<ROOT, DOMAIN>(
private val wrapper: Wrapper<ROOT>,
private val empty: ROOT,
private val toDomain: (ROOT) -> DOMAIN,
private val toRoot: (DOMAIN) -> ROOT,
) {
fun domain(): DOMAIN = toDomain(empty)
fun roundTrip(domain: DOMAIN): ROOT = toRoot(domain)
fun label(): String = wrapper.name
}
// FILE: Types.kt
package repro
class Entry(val id: String)
class RootDto(val entries: List<Entry>)
// FILE: Main.kt
package repro
fun box(): String {
val store =
Store<RootDto, List<Entry>>(
Wrapper("local"),
RootDto(listOf(Entry("a"))),
{ dto -> dto.entries },
{ list -> RootDto(list) },
)
if (store.domain().size != 1) return "fail size"
if (store.roundTrip(listOf(Entry("c"))).entries.single().id != "c") return "fail trip"
return "OK"
}

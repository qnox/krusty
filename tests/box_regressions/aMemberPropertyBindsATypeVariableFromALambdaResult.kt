// FILE: Main.kt
package repro
class ItemDto(val id: String)
class Item(val id: String, val tag: String)
class Repo {
    private val items = listOf(ItemDto("a"), ItemDto("b")).map { Item(it.id, "t") }
    fun find(key: String): Item? = items.find { it.id == key }
    fun tags(): String = items.joinToString(",") { it.tag }
}
fun box(): String {
    val repo = Repo()
    if (repo.find("b")?.id != "b") return "fail find"
    if (repo.find("z") != null) return "fail miss"
    if (repo.tags() != "t,t") return "fail tags: " + repo.tags()
    return "OK"
}

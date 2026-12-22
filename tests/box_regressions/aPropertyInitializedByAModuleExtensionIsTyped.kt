// FILE: Main.kt
package repro
class ItemDto(val id: String)
class Item(val id: String)
fun ItemDto.toDomain(): Item = Item(id)
class Repo {
    private val direct = ItemDto("a").toDomain()
    fun value(): String = direct.id
}
fun box(): String = if (Repo().value() == "a") "OK" else "fail"

// FILE: Model.kt
package sample.model
class Item
// FILE: First.kt
package sample.first
import sample.model.Item
val Item.label: String get() = "OK"
// FILE: Second.kt
package sample.second
import sample.model.Item
val Item.label: Int get() = 1
// FILE: Entry.kt
package sample.use
import sample.first.label as selectedLabel
import sample.model.Item
fun box(): String = Item().selectedLabel

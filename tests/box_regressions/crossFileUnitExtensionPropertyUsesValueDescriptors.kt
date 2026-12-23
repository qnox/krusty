// FILE: Model.kt
package sample.model
class Item(var touched: Boolean)
// FILE: Extension.kt
package sample.extension
import sample.model.Item
var Item.signal: Unit
    get() = Unit
    set(value) { touched = value == Unit }
// FILE: Entry.kt
package sample.use
import sample.extension.signal
import sample.model.Item
fun box(): String {
    val item = Item(false)
    item.signal = Unit
    val direct: Unit = item.signal
    return if (item.touched && direct == Unit) "OK" else "FAIL"
}

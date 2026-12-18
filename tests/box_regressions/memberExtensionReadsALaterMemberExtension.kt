// A member extension whose expression body calls a LATER member extension on the same receiver.
// 
// The call is unqualified, so it reaches the bare-name seam, and the declaration it names is a
// member of an enclosing `this` — which the module index does not carry. Left undetermined, the
// first extension settled to `Unit` and `.length` on its result was an unresolved reference.

class Item
class Mapper {
  fun Item.first() = second()
  fun Item.second() = "OK"
  fun convert(item: Item): String = item.first()
}
fun box(): String = Mapper().convert(Item())

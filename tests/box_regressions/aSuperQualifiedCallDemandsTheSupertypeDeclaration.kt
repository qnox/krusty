// A `super`-qualified call to a member whose return is inferred.
// 
// `super<B>.foo()` names a SUPERTYPE's declaration, and the qualifier is encoded on the receiver
// name — it has no expression type, so the ordinary receiver route says nothing about it. Falling
// back to the receiver tower offers this class, whose same-named member is the one being
// determined, so the demand declined on a cycle of its own making and the override settled to
// `Unit`. Byte-identical to kotlinc 2.4.10 with the qualifier resolved.

open class Base { open fun tag() = "OK" }
open class Middle : Base() { override fun tag() = super.tag() }
interface Marker
class Leaf : Marker, Middle() { override fun tag() = super<Middle>.tag() }
fun box(): String = Leaf().tag()

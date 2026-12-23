// Each file of a package resolves signatures through its OWN imports. Two sibling files alias
// different classes to the same name, and every inferred signature (a function's return, a
// property's type, one declaration inferred from another) must bind the alias of the file that
// declares it, however many signatures of the other file were inferred first.
// FILE: First.kt
package pick.first
class Item { fun tag() = "first" }
// FILE: Second.kt
package pick.second
class Item { fun tag() = "second" }
// FILE: UseFirst.kt
package pick.use
import pick.first.Item as Picked
fun first() = Picked()
val firstAgain = first()
fun firstTag() = firstAgain.tag()
// FILE: UseSecond.kt
package pick.use
import pick.second.Item as Picked
fun second() = Picked()
val secondAgain = second()
fun secondTag() = secondAgain.tag()
// FILE: Box.kt
package pick.use
fun box(): String {
val one: pick.first.Item = first()
val two: pick.second.Item = second()
return if (one.tag() + firstTag() + two.tag() + secondTag() == "firstfirstsecondsecond") "OK" else "fail"
}

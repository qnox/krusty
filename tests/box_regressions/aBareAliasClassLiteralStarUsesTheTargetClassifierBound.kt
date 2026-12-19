// The generated star retains the expanded classifier parameter's readable bound. The class
// literal is therefore assignable where `Box`'s projected argument must remain below `Node`;
// treating the generated projection as an unbounded `Any?` loses that declaration-owned fact.

import kotlin.reflect.KClass

open class Node(val text: String)
class Box<T : Node>
typealias Alias<T> = Box<T>

fun acceptsBound(type: KClass<out Box<out Node>>): String = "OK"

fun box(): String = acceptsBound(Alias::class)

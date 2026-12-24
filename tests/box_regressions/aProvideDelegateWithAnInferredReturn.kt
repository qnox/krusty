// A delegated property whose `provideDelegate` has an INFERRED return.
// 
// The delegate convention is read from the symbol table, where `provideDelegate`'s return is still
// the marker while its own body is being typed. Taking that as the stored type loses `getValue`
// entirely, and the property reports "cannot infer the type" for a program kotlinc accepts. The
// caller has already resolved that step, so an undetermined answer there is not an answer.

import kotlin.reflect.KProperty
class Slot {
  operator fun provideDelegate(thisRef: Any?, property: KProperty<*>) = this
  operator fun getValue(thisRef: Any?, property: KProperty<*>) = "OK"
}
class Holder { val held by Slot() }
fun box(): String = Holder().held

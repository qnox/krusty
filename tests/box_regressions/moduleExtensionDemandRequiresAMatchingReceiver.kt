// A module-level extension answers a receiver demand ONLY when its receiver matches.
// 
// `provideDelegate` here is declared on `String`, so it says nothing about a `Wrapper` delegate.
// Answered on spelling alone it retyped the property from the wrong declaration's result — a
// wrong descriptor and wrong `@Metadata`, with no diagnostic anywhere.

class Wrapper<T>(val value: T) {
  operator fun getValue(thisRef: Any?, property: Any?) = value
}
operator fun String.provideDelegate(thisRef: Any?, property: Any?) = Wrapper(1)
val held by Wrapper("OK")
fun box(): String = held

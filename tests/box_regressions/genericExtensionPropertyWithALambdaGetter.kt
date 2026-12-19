// A generic EXTENSION property whose getter is a lambda mentioning the property's own formal.
// 
// The walk types the lambda's parameter as an error and the whole property as `(<error>) -> T`.
// Registered with that shape it resolved at every use site and carried `<error>` into `@Metadata`.

val <T : CharSequence> T.identity
  get() = { value: T -> value }
fun box(): String = "OK".identity("OK")

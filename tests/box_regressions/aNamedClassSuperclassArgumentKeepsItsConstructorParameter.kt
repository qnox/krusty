
open class Carrier<T>(val value: T)
class Named<T>(value: T) : Carrier<List<T>>(listOf(value))
fun box(): String = Named("OK").value.single()

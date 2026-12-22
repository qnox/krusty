
fun interface Reader<A, B> { fun read(a: A): B }

class Level(val name: String)

fun reader() = Reader<Any?, Level> { _ -> Level("OK") }

fun box(): String = reader().read(null).name

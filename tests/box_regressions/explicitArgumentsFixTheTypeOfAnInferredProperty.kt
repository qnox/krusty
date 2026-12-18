
fun interface Reader<in A, out B> { fun read(a: A): B }

class Level(val name: String)

val reader = Reader<Any?, Level> { _ -> Level("OK") }
val name = reader.read(null).name

fun box(): String = name

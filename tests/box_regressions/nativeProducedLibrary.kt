// MODULE: greeting
class Greeter(private val name: String) {
    fun greet(): String = "Hello, " + name
}

fun answer(): Int = 42

// MODULE: main(greeting)
fun box(): String {
    if (answer() != 42) return "answer"
    if (Greeter("krusty").greet() != "Hello, krusty") return "greet"
    return "OK"
}

// A private member with a body of one library's interface, called by the interface's own default
// member, runs as the member itself for the class of another library that inherits the default, on
// every lane (on Native and Wasm the libraries' bodies are lowered from their KLIBs).
// MODULE: api
interface Engine {
    private fun decorate(text: String): String = "engine:$text"

    fun run(text: String): String = decorate(text)
}

// MODULE: impl(api)
class DefaultEngine : Engine

// MODULE: main(impl, api)
fun box(): String {
    val result = DefaultEngine().run("go")
    return if (result == "engine:go") "OK" else result
}

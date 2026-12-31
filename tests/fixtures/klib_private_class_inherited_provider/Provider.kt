package provider

// A public class of another library, as the serialization core's decoder is: its protected final
// member is inherited, never declared, by a class private to a file of the library using it.
abstract class Provider {
    protected fun tags(): String = "tags"
    abstract fun current(): String
}

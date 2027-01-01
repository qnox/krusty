// TARGET_BACKEND: JVM
// `Hashtable.size()` is the property `Map.size`, and it also overrides `Dictionary.size()`: a
// subclass of an abstract `Hashtable` subclass has nothing left to implement, and the method stays
// callable through `Dictionary`.
import java.security.Provider
import java.util.Dictionary

fun box(): String {
    val provider = object : Provider("P", 1.0, "") {}
    provider["k"] = "v"
    val dictionary: Dictionary<Any, Any> = provider
    return if (provider.size == dictionary.size()) "OK" else "fail"
}

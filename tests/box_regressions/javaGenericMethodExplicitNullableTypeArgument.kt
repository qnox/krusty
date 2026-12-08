// TARGET_BACKEND: JVM
// WITH_STDLIB
// PLATFORM-SPECIFIC: the parameter is a Java method's type variable used as a type argument.

// A Java type variable is flexible where it is used as a type argument. Binding it to a nullable
// type through an explicit type argument gives `(String & Any)..String?`, so `Class<T>` takes both
// `Class<String>` and `Class<String?>`.
// FILE: Fields.java
public class Fields {
    public static <T> T read(Object owner, Class<T> type, String name) {
        return type.cast(name);
    }
}

// FILE: main.kt
fun box(): String {
    val value = Fields.read<String?>(Any(), String::class.java, "OK")
    return value ?: "Fail: null"
}

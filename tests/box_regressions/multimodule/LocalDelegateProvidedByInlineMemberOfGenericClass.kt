// MODULE: lib
// FILE: lib.kt
package lib

class Provider<T>(val value: T) {
    inline operator fun provideDelegate(thisRef: Any?, property: Any?) = Cell(value)
}

class Cell<T>(var value: T) {
    inline operator fun getValue(thisRef: Any?, property: Any?) = value

    inline operator fun setValue(thisRef: Any?, property: Any?, newValue: T) {
        value = newValue
    }
}

// MODULE: main(lib)
// FILE: main.kt
import lib.*

fun box(): String {
    val read by Provider("OK")
    var written by Provider(1)
    written = 2
    if (written != 2) return "written: $written"
    return read
}

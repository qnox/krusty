// Native's stdlib maps a string's case through a reference array it builds with `arrayOf`, so this
// runs on the KLIB lanes only when that factory lowers from the library body.
fun box(): String = "ok".uppercase()

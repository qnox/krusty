enum class Color { RED, GREEN, BLUE }
fun box(): String {
val c = enumValueOf<Color>("GREEN")
val all = enumValues<Color>()
if (c != Color.GREEN) return "f1"
if (all.size != 3 || all[0] != Color.RED || all[2] != Color.BLUE) return "f2"
return "OK"
}

// OVERLOADED module functions with inferred returns, called from another inferred body.

fun render(x: Int) = "int"
fun render(x: String) = "string"
fun useInt(x: Int) = render(x)
fun useString(x: String) = render(x)
fun box(): String =
  if (useInt(1) == "int" && useString("s") == "string") "OK" else "FAIL"

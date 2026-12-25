object Registry {
  val names: MutableList<String> = ArrayList()
  val label = "o"
}
fun box(): String {
  Registry.names.add("OK")
  return if (Registry.label == "o") Registry.names.single() else "fail"
}

class Box(val label: String) { fun shout(): String = label }
fun pick(b: Boolean): Box? = if (b) Box("hi") else null
fun safeLabel(b: Boolean): String = pick(b)?.shout() ?: "none"
fun safeProp(b: Boolean): String = pick(b)?.label ?: "none"
fun box(): String {
  if (safeLabel(true) != "hi") return "f1"
  if (safeLabel(false) != "none") return "f2"
  if (safeProp(true) != "hi") return "f3"
  if (safeProp(false) != "none") return "f4"
  if (pick(true)?.shout() != "hi") return "f5"
  if (pick(false)?.shout() != null) return "f6"
  return "OK"
}

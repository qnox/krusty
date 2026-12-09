class Bus { fun <T> use(block: String.() -> T): T = "ab".block() }
fun box(): String {
  val length = Bus().use(fun(s) = s.length)
  return if (length == 2) "OK" else "FAIL: $length"
}

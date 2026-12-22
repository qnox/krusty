object Limits {
  private const val LOW = 3
  const val MID = 4
  private val pattern = Regex("[a-z]+")
  private const val HIGH = 5
  val names: List<String> = listOf("ok")
  fun accepts(s: String): Boolean = s.length in LOW..HIGH && pattern.matches(s)
}
fun box(): String = if (Limits.accepts("okay") && Limits.MID == 4) Limits.names.single().uppercase() else "fail"

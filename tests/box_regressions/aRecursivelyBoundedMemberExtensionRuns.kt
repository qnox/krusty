class Stat(val nanos: Long)
class Report(val stats: List<Stat>) {
  fun render(): String = buildString {
   top("total") { 7L }
  }
  private fun <R : Comparable<R>> StringBuilder.top(name: String, measure: () -> R) {
   append(name).append('=').append(measure())
  }
}
fun box(): String {
  val rendered = Report(listOf(Stat(1))).render()
  return if (rendered == "total=7") "OK" else rendered
}

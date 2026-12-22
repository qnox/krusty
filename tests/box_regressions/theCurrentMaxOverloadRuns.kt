fun largest(values: List<Long>): Long = values.max()
fun box(): String {
  val largest = largest(listOf(3L, 7L, 5L))
  return if (largest == 7L) "OK" else "$largest"
}

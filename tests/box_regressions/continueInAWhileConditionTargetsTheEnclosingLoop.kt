// The pre-test loop is not in scope while its own condition is evaluated, so an unlabeled
// `continue` there resumes the enclosing loop rather than targeting the loop being entered.

fun box(): String {
var iterations = 0
while (++iterations < 3) {
while (continue) {
return "FAIL-inner"
}
return "FAIL-outer"
}
return if (iterations == 3) "OK" else "FAIL-count: $iterations"
}

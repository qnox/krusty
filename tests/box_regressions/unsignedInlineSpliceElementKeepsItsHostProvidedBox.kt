// Receiver coercion must not disturb a lambda parameter whose value comes from the inline host's
// own iteration. `map` passes a `List` receiver and obtains each element from `Iterator.next()`;
// that element is already boxed as `kotlin/UInt`, independently of the receiver-to-first-argument
// boundary exercised by the scope-function regression in `unsigned_classpath_call_e2e`.
// 
// The value is `4294967295u`, whose signed reading is `-1`, so a wrong box that verifies and runs is
// caught as a wrong answer rather than passing silently. This remains a strict assertion to pin the
// separation between receiver realization and values produced inside an inline host.

fun box(): String =
if (listOf(4294967295u).map { it }.first().toString() == "4294967295") "OK" else "bad"

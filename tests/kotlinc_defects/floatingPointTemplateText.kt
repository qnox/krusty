// A body template over a `Double` constant: the JVM and kotlinc-native fold its text, kotlinc-wasm
// leaves it to the run-time `toString`.
fun box(): String = "${1e-5}"

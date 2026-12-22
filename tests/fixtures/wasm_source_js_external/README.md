# Source Kotlin/Wasm external JavaScript functions

The source declares global external functions directly, and calls the JavaScript host with a scalar, a string, a renamed binding and plain Kotlin callbacks. The callback returning a string exercises conversion in both directions. The Wasm/JS conformance test builds and runs this program with the selected official Kotlin/Wasm release and the same host module, then compares the complete guest output with Krusty’s output.

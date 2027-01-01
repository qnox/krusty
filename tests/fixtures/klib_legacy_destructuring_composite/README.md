# A destructuring declaration from Kotlin/Wasm 2.0.0

Kotlin/Wasm 2.0.0 serializes `val (number, text) = pair` as a composite block with the
`DESTRUCTURING_DECLARATION` origin that declares the temporary and both variables, which stay
visible to the statements after it. The consumer calls the function whose body holds it.

The test produces the library from `Producer.kt` with the Kotlin 2.0.0 compiler and its Wasm JS
standard library under `-language-version 1.9`, the frontend that writes the composite, so no
archive is kept in the repository.

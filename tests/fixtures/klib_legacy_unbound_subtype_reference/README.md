# An unbound reference to an inherited member, from Kotlin/Wasm 2.0.0

`Sub::label` names a member that `Base` declares, through its subclass `Sub`, without binding a
receiver: the function value takes the `Sub` as its first argument. The consumer calls the function
whose body holds that reference.

The test produces the library from `Producer.kt` with the Kotlin 2.0.0 compiler and its Wasm JS
standard library under `-language-version 1.9`, so no archive is kept in the repository.

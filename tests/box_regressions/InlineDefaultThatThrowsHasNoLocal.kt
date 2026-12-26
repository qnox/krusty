// KOTLINC_VERSION: [2.5.0,)
// kotlinc 2.4 cannot inline this call at all (KT-85104).
// MODULE: lib
// An inline function of another module whose omitted default ends the call (`TODO()`) stores
// nothing, so its parameter has no debug range in the caller.
inline fun required(value: String = TODO()) = value

// MODULE: main(lib)
fun box(): String {
    try {
        required()
        return "Fail: expected NotImplementedError"
    } catch (e: NotImplementedError) {
    }
    return required("OK")
}

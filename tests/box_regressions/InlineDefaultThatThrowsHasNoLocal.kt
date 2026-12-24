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

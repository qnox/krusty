
class JavaValue { val io: String = "OK" }
class Host { val java = JavaValue(); fun result(): String = java.io }
fun box(): String = Host().result()

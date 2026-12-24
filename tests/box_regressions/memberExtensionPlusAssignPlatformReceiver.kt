// TARGET_BACKEND: JVM
// FULL_JDK
// PLATFORM-SPECIFIC: a Java platform value that is null at run time exists only on the JVM; the
// non-null extension receiver of a member-extension plusAssign is checked before the right operand.
var rightOperandCalls = 0

fun rightOperand(): Int {
    rightOperandCalls++
    return 1
}

class PlatformReceiver {
    fun run(): String {
        val absent = System.getProperty("krusty.absent.property")
        try {
            absent += rightOperand()
        } catch (e: NullPointerException) {
            return if (rightOperandCalls == 0) "OK" else "right operand ran first"
        }
        return "no null check"
    }

    operator fun String.plusAssign(amount: Int) {
        length + amount
    }
}

fun box(): String = PlatformReceiver().run()

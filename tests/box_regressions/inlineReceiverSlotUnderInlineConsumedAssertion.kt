// TARGET_BACKEND: JVM
// FULL_JDK
// WITH_STDLIB
// PLATFORM-SPECIFIC: the receiver is a Java call, and the slot layout is the JVM backend's.

// An implicit not-null assertion that is the receiver of another inline call is that call's own
// parameter store, not a temporary held across the operand: the enclosing `use` stores its
// receiver in the first free slot, below the slots the inner inline body takes.
import java.nio.file.Files
import java.nio.file.Path

fun readerUse(path: Path): Int = Files.newInputStream(path).reader().use { it.read() }

fun bufferedReaderUse(path: Path): Int = Files.newInputStream(path).bufferedReader().use { it.read() }

fun bufferedUse(path: Path): Int = Files.newInputStream(path).buffered().use { it.read() }

fun box(): String {
    val file = Files.createTempFile("slot", ".txt")
    try {
        Files.write(file, "abc".toByteArray())
        if (readerUse(file) != 'a'.code) return "FAIL reader"
        if (bufferedReaderUse(file) != 'a'.code) return "FAIL bufferedReader"
        if (bufferedUse(file) != 'a'.code) return "FAIL buffered"
    } finally {
        Files.delete(file)
    }
    return "OK"
}

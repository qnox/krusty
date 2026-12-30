// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: the superclass is a Java class implementing CharSequence, whose `length()`
// is the property `length` and no second member to implement.
// FILE: JavaText.java
public class JavaText implements CharSequence {
    public int length() {
        return 2;
    }

    public char charAt(int index) {
        return index == 0 ? 'O' : 'K';
    }

    public CharSequence subSequence(int start, int end) {
        return this;
    }
}

// FILE: middle.kt
open class Middle : JavaText()

// FILE: box.kt
class Leaf : Middle()

fun box(): String {
    val leaf = Leaf()
    return if (leaf.length == 2) "${leaf[0]}${leaf[1]}" else "fail: ${leaf.length}"
}

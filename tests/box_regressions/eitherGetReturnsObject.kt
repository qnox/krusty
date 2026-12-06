// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: Java `Either<String, Integer>.get()` returns `Object`, beside `getLeft`/`getRight`
// and the `setCode` overloads that take `String` and `Integer`. The read is the getter's
// `Either`, and `get()` is that method.

// FILE: Either.java
public class Either<L, R> {
    private final L left;
    private final R right;

    public Either(L left, R right) {
        this.left = left;
        this.right = right;
    }

    public static <L, R> Either<L, R> forLeft(L left) {
        return new Either<L, R>(left, null);
    }

    public static <L, R> Either<L, R> forRight(R right) {
        return new Either<L, R>(null, right);
    }

    public L getLeft() {
        return left;
    }

    public R getRight() {
        return right;
    }

    public Object get() {
        if (left != null) {
            return left;
        }
        if (right != null) {
            return right;
        }
        return null;
    }
}

// FILE: Diagnostic.java
public class Diagnostic {
    private Either<String, Integer> code;

    public Either<String, Integer> getCode() {
        return code;
    }

    public void setCode(Either<String, Integer> code) {
        this.code = code;
    }

    public void setCode(String code) {
        this.code = code == null ? null : Either.forLeft(code);
    }

    public void setCode(Integer code) {
        this.code = code == null ? null : Either.forRight(code);
    }

    public static Diagnostic withCode(String code) {
        Diagnostic diagnostic = new Diagnostic();
        diagnostic.setCode(code);
        return diagnostic;
    }

    public static Diagnostic withCode(int code) {
        Diagnostic diagnostic = new Diagnostic();
        diagnostic.setCode(Integer.valueOf(code));
        return diagnostic;
    }
}

// FILE: box.kt
fun quickFixOptions(diagnostic: Diagnostic): List<String> {
    val code = diagnostic.code?.get()?.toString() ?: return emptyList()
    return listOf(code)
}

fun box(): String {
    val text = quickFixOptions(Diagnostic.withCode("E501"))
    if (text != listOf("E501")) return "text:$text"
    val number = quickFixOptions(Diagnostic.withCode(7))
    if (number != listOf("7")) return "number:$number"
    return "OK"
}

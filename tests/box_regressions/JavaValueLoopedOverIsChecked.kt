// TARGET_BACKEND: JVM
// PLATFORM-SPECIFIC: values of a Java class; the check on them is a JVM intrinsic call.

// FILE: Source.java
import java.util.Arrays;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

public class Source {
    public static String[] words = {"a", "b"};
    public static int[] numbers = {1, 2};
    public static String text = "cd";
    public static StringBuilder builder = new StringBuilder("ef");
    public static List<String> list = Arrays.asList("g", "h");
    public static Map<String, String> map = new LinkedHashMap<>();
    public static Source absent = null;
    public static Source present = new Source();

    static {
        map.put("i", "j");
    }

    public static Iterator<String> iterator() {
        return list.iterator();
    }

    public static String[] words() {
        return words;
    }
}

// FILE: main.kt
fun words(): String { var r = ""; for (word in Source.words) r += word; return r }
fun returnedWords(): String { var r = ""; for (word in Source.words()) r += word; return r }
fun numbers(): Int { var r = 0; for (number in Source.numbers) r += number; return r }
fun text(): String { var r = ""; for (c in Source.text) r += c; return r }
fun builder(): String { var r = ""; for (c in Source.builder) r += c; return r }
fun list(): String { var r = ""; for (item in Source.list) r += item; return r }
fun map(): String { var r = ""; for (entry in Source.map) r += entry.key; return r }
fun iterator(): String { var r = ""; for (item in Source.iterator()) r += item; return r }

operator fun Source?.iterator(): Iterator<String> = listOf(if (this == null) "-" else "+").iterator()
fun absent(): String { var r = ""; for (item in Source.absent) r += item; return r }
fun present(): String { var r = ""; for (item in Source.present) r += item; return r }

fun box(): String {
    val got = words() + returnedWords() + numbers() + text() + builder() + list() + map() + iterator() + absent() + present()
    return if (got == "abab3cdefghigh-+") "OK" else got
}

import java.util.ArrayList;
import java.util.HashMap;
import java.util.List;

/** Prints the order of 7 to 22 keys that share bucket 0, after {@code args[0]} other keys. */
public class TreeBucket {
    public static void main(String[] args) {
        int others = Integer.parseInt(args[0]);
        for (int count = 7; count <= 22; count++) {
            HashMap<Integer, Integer> map = new HashMap<>();
            for (int i = 1; i <= others; i++) map.put(i, -i);
            for (int i = 0; i < count; i++) map.put(i << 26, i);
            List<Integer> shared = new ArrayList<>(map.values());
            shared.removeIf(value -> value < 0);
            System.out.println(count + ": " + shared);
        }
    }
}

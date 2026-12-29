import java.util.HashMap;

/** Prints the order of 1 to 20 keys that share bucket 0 of a 16-bucket table. */
public class BucketGrowth {
    public static void main(String[] args) {
        for (int count = 1; count <= 20; count++) {
            HashMap<Integer, Integer> map = new HashMap<>();
            for (int i = 0; i < count; i++) map.put(i * 16, i);
            System.out.println(count + ": " + map.values());
        }
    }
}

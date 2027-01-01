import java.util.HashMap;

/**
 * Prints the positions of {@code args[0]} small keys and then {@code args[1]} multiples of 64 in
 * iteration order. The multiples share bucket 0 until the table doubles past 64 buckets.
 */
public class Split {
    public static void main(String[] args) {
        int others = Integer.parseInt(args[0]);
        int shared = Integer.parseInt(args[1]);
        HashMap<Integer, Integer> map = new HashMap<>();
        for (int i = 1; i <= others; i++) map.put(i, map.size());
        for (int i = 0; i < shared; i++) map.put(i * 64, map.size());
        System.out.println(map.values());
    }
}

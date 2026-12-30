import java.util.HashMap;
import java.util.LinkedHashSet;
import java.util.Random;

/** Prints {@code args[1]} random key sets and their iteration order; {@code args[0]} is the seed. */
public class Generate {
    private static final int[] MAX_SIZE = {5000, 150, 24, 200, 200, 160};

    public static void main(String[] args) {
        Random random = new Random(Long.parseLong(args[0]));
        int cases = Integer.parseInt(args[1]);
        for (int i = 0; i < cases; i++) {
            int kind = i % MAX_SIZE.length;
            int attempts = 1 + random.nextInt(MAX_SIZE[kind]);
            LinkedHashSet<Integer> keys = new LinkedHashSet<>();
            for (int j = 0; j < attempts; j++) keys.add(key(kind, random));

            HashMap<Integer, Integer> map = new HashMap<>();
            StringBuilder line = new StringBuilder();
            for (Integer key : keys) {
                map.put(key, map.size());
                line.append(key).append(' ');
            }
            line.append('|');
            for (Integer position : map.values()) line.append(' ').append(position);
            System.out.println(line);
        }
    }

    private static int key(int kind, Random random) {
        return switch (kind) {
            case 0 -> random.nextInt(); // uniform
            case 1 -> random.nextInt(3000); // dense
            case 2 -> random.nextInt(8) << (random.nextInt(4) * 8) | random.nextInt(3); // clustered
            case 3 -> random.nextInt(64) << 26 | random.nextInt(7); // seven crowded buckets
            case 4 -> random.nextInt(500) * 4096 + (random.nextInt(3) << 20); // crowded, splitting
            default -> random.nextInt(40) << 16 ^ random.nextInt(4); // crowded in small tables
        };
    }
}

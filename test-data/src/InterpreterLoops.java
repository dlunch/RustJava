public class InterpreterLoops {
    private int total;
    private final int[] values = new int[16];

    public static int pure(int count) {
        int sum = 0;
        for (int i = 0; i < count; i++) {
            int value = i * 31 - count;
            value = value < 0 ? -value : value;
            value = value < 10000 ? value : 10000;
            value = value > 7 ? value : 7;
            sum += value;
        }
        return sum;
    }

    public static int javaCalls(int count) {
        int sum = 0;
        for (int i = 0; i < count; i++) {
            sum += max(min(abs(i * 31 - count), 10000), 7);
        }
        return sum;
    }

    public static int runtimeCalls(int count) {
        int sum = 0;
        for (int i = 0; i < count; i++) {
            sum += Math.max(Math.min(Math.abs(i * 31 - count), 10000), 7);
        }
        return sum;
    }

    private static int abs(int value) {
        return value < 0 ? -value : value;
    }

    private static int min(int left, int right) {
        return left < right ? left : right;
    }

    private static int max(int left, int right) {
        return left > right ? left : right;
    }

    public static int specialCalls(int count) {
        InterpreterLoops receiver = new InterpreterLoops();
        int sum = 0;
        for (int i = 0; i < count; i++) {
            sum += receiver.specialMax(receiver.specialMin(receiver.specialAbs(i * 31 - count), 10000), 7);
        }
        return sum;
    }

    private int specialAbs(int value) {
        return value < 0 ? -value : value;
    }

    private int specialMin(int left, int right) {
        return left < right ? left : right;
    }

    private int specialMax(int left, int right) {
        return left > right ? left : right;
    }

    public static int virtualCalls(int count) {
        InterpreterLoops receiver = new InterpreterLoops();
        int sum = 0;
        for (int i = 0; i < count; i++) {
            sum += receiver.virtualMax(receiver.virtualMin(receiver.virtualAbs(i * 31 - count), 10000), 7);
        }
        return sum;
    }

    public int virtualAbs(int value) {
        return value < 0 ? -value : value;
    }

    public int virtualMin(int left, int right) {
        return left < right ? left : right;
    }

    public int virtualMax(int left, int right) {
        return left > right ? left : right;
    }

    public static int objects(int count) {
        InterpreterLoops loops = new InterpreterLoops();
        for (int i = 0; i < count; i++) {
            int[] values = loops.values;
            int slot = i & (values.length - 1);
            values[slot] += i;
            loops.total += values[slot] & 1023;
        }
        return loops.total;
    }

    public static void main(String[] args) {
        for (int count : new int[] {0, 1, 1000}) {
            System.out.println(pure(count));
            System.out.println(javaCalls(count));
            System.out.println(runtimeCalls(count));
            System.out.println(specialCalls(count));
            System.out.println(virtualCalls(count));
            System.out.println(objects(count));
        }
    }
}

public class BusyWait extends Thread {
    private static volatile boolean ready;

    public void run() {
        ready = true;
    }

    public static void main(String[] args) {
        new BusyWait().start();
        while (!ready) {
        }
        System.out.println("ready");
    }
}

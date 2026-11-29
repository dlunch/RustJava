// IncompatibleStatic is compiled against a version of StaleHolder that declares `shared`
// as a static field (so javac emits getstatic), while the committed StaleHolder.class
// declares it as an instance field. A stale client hitting getstatic on a now-instance
// field must fail with IncompatibleClassChangeError (JVMS 5.4.3.2 / getstatic), and the
// same instruction must fail the same way when it runs again.
// Rebuild from the repository root:
// classes=$(mktemp -d)
// printf 'public class StaleHolder { static int shared = 5; }\n' > "$classes"/StaleHolder.java
// javac --release 21 -cp "$classes" -implicit:none -d test-data test-data/src/IncompatibleStatic.java
// rm -r "$classes"
public class IncompatibleStatic {
    public static void main(String[] args) {
        for (int i = 0; i < 2; i++) {
            try {
                System.out.println(StaleHolder.shared);
            } catch (Throwable t) {
                System.out.println(t.getClass().getName());
            }
        }
    }
}

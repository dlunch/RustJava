// MissingFieldOnNull is compiled against a version of StaleHolder that declares an instance
// field `removed`, which the committed StaleHolder.class lacks. Field resolution precedes the
// receiver's null check (JVMS getfield / putfield), so a null receiver still fails with
// NoSuchFieldError, and the same instructions fail the same way when they run again.
// Rebuild from the repository root:
// classes=$(mktemp -d)
// printf 'public class StaleHolder { int removed; }\n' > "$classes"/StaleHolder.java
// javac --release 21 -cp "$classes" -implicit:none -d test-data test-data/src/MissingFieldOnNull.java
// rm -r "$classes"
public class MissingFieldOnNull {
    public static void main(String[] args) {
        StaleHolder holder = null;
        for (int i = 0; i < 2; i++) {
            try {
                System.out.println(holder.removed);
            } catch (Throwable t) {
                System.out.println(t.getClass().getName());
            }
            try {
                holder.removed = 1;
            } catch (Throwable t) {
                System.out.println(t.getClass().getName());
            }
        }
    }
}

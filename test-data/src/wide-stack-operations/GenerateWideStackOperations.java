// javac emits only some forms of these stack instructions, so this program writes the fixture class directly.
// Rebuild from the repository root with JDK 24 or newer:
// java test-data/src/wide-stack-operations/GenerateWideStackOperations.java test-data/WideStackOperations.class
// java -cp test-data WideStackOperations > test-data/WideStackOperations.txt
import java.lang.classfile.ClassFile;
import java.lang.classfile.CodeBuilder;
import java.lang.classfile.Opcode;
import java.lang.classfile.TypeKind;
import java.lang.classfile.instruction.StackInstruction;
import java.lang.constant.ClassDesc;
import java.lang.constant.ConstantDesc;
import java.lang.constant.ConstantDescs;
import java.lang.constant.MethodTypeDesc;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.List;

public class GenerateWideStackOperations {
    // Each case pushes `values`, runs `opcode`, then prints the resulting stack from bottom to top.
    record Case(String name, Opcode opcode, List<Object> values, List<TypeKind> result) {}

    static final TypeKind I = TypeKind.INT;
    static final TypeKind J = TypeKind.LONG;
    static final TypeKind D = TypeKind.DOUBLE;
    static final TypeKind A = TypeKind.REFERENCE;

    static final List<Case> CASES = List.of(
        new Case("swap ints", Opcode.SWAP, List.of(1, 2), List.of(I, I)),
        new Case("swap int and reference", Opcode.SWAP, List.of(1, "a"), List.of(A, I)),
        new Case("dup_x1 ints", Opcode.DUP_X1, List.of(1, 2), List.of(I, I, I)),
        new Case("dup_x1 reference and int", Opcode.DUP_X1, List.of("a", 2), List.of(I, A, I)),
        new Case("dup_x2 three category 1", Opcode.DUP_X2, List.of(1, "b", 3), List.of(I, I, A, I)),
        new Case("dup_x2 under long", Opcode.DUP_X2, List.of(10L, 3), List.of(I, J, I)),
        new Case("dup2 two category 1", Opcode.DUP2, List.of("a", 2), List.of(A, I, A, I)),
        new Case("dup2 double", Opcode.DUP2, List.of(2.5), List.of(D, D)),
        new Case("dup2_x1 three category 1", Opcode.DUP2_X1, List.of(1, 2, "c"), List.of(I, A, I, I, A)),
        new Case("dup2_x1 long over int", Opcode.DUP2_X1, List.of(1, 20L), List.of(J, I, J)),
        new Case("dup2_x2 four category 1", Opcode.DUP2_X2, List.of(1, 2, "c", 4), List.of(A, I, I, I, A, I)),
        new Case("dup2_x2 long over two category 1", Opcode.DUP2_X2, List.of(1, "b", 30L), List.of(J, I, A, J)),
        new Case("dup2_x2 two category 1 over double", Opcode.DUP2_X2, List.of(1.5, 2, 3), List.of(I, I, D, I, I)),
        new Case("dup2_x2 long over double", Opcode.DUP2_X2, List.of(1.5, 40L), List.of(J, D, J)),
        new Case("pop2 two category 1", Opcode.POP2, List.of(1, 2, "c"), List.of(I)),
        new Case("pop2 long", Opcode.POP2, List.of(1, 50L), List.of(I))
    );

    public static void main(String[] args) throws Exception {
        ClassDesc self = ClassDesc.of("WideStackOperations");
        ClassDesc printStream = ClassDesc.of("java.io.PrintStream");
        byte[] bytes = ClassFile.of().build(self, clazz -> {
            clazz.withVersion(ClassFile.JAVA_8_VERSION, 0);
            clazz.withFlags(ClassFile.ACC_PUBLIC);
            clazz.withMethodBody("main", MethodTypeDesc.of(ConstantDescs.CD_void, ConstantDescs.CD_String.arrayType()),
                ClassFile.ACC_PUBLIC | ClassFile.ACC_STATIC, code -> {
                    for (Case c : CASES) {
                        println(code, printStream, () -> code.ldc(c.name()), TypeKind.REFERENCE);
                        for (Object value : c.values()) {
                            code.loadConstant((ConstantDesc) value);
                        }
                        code.with(StackInstruction.of(c.opcode()));
                        // Store from the top so the locals hold the stack bottom to top.
                        int[] slots = new int[c.result().size()];
                        int next = 1;
                        for (int i = 0; i < slots.length; i++) {
                            slots[i] = next;
                            next += c.result().get(i).slotSize();
                        }
                        for (int i = slots.length - 1; i >= 0; i--) {
                            code.storeLocal(c.result().get(i), slots[i]);
                        }
                        for (int i = 0; i < slots.length; i++) {
                            int slot = slots[i];
                            TypeKind kind = c.result().get(i);
                            println(code, printStream, () -> code.loadLocal(kind, slot), kind);
                        }
                    }
                    code.return_();
                });
        });
        Files.write(Path.of(args[0]), bytes);
    }

    static void println(CodeBuilder code, ClassDesc printStream, Runnable load, TypeKind kind) {
        code.getstatic(ClassDesc.of("java.lang.System"), "out", printStream);
        load.run();
        ClassDesc argument = switch (kind) {
            case INT -> ConstantDescs.CD_int;
            case LONG -> ConstantDescs.CD_long;
            case DOUBLE -> ConstantDescs.CD_double;
            default -> ConstantDescs.CD_Object;
        };
        code.invokevirtual(printStream, "println", MethodTypeDesc.of(ConstantDescs.CD_void, argument));
    }
}

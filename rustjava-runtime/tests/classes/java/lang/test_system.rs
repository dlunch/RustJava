use alloc::{collections::BTreeMap, sync::Arc, vec};

use jvm::{ArrayElement, ClassInstanceRef, JavaError, Jvm, Result, runtime::JavaLangString};
use jvm_types::{FieldAccessFlags, MethodAccessFlags};
use rustjava_runtime::{
    Runtime,
    classes::java::{
        io::{InputStream, PrintStream},
        lang::{Object, Runtime as JavaRuntime, String, System},
        util::Properties,
    },
};
use test_utils::{TestRuntime, create_test_jvm};

#[tokio::test]
async fn test_arraycopy_rejects_null_arrays() -> Result<()> {
    let jvm = create_test_jvm(Arc::new(TestRuntime::new(BTreeMap::new()))).await?;
    let array = jvm.instantiate_array("B", 1).await?;
    for (source, destination) in [(None, Some(array.clone())), (Some(array), None), (None, None)] {
        let result: Result<()> = jvm
            .invoke_static(
                "java/lang/System",
                "arraycopy",
                "(Ljava/lang/Object;ILjava/lang/Object;II)V",
                (source, 0, destination, 0, 0),
            )
            .await;
        let Err(JavaError::JavaException(exception)) = result else {
            panic!("arraycopy must reject null arrays even for zero length");
        };
        assert!(jvm.is_instance(exception.as_ref(), "java/lang/NullPointerException"));
    }
    Ok(())
}

#[tokio::test]
async fn test_arraycopy_checks_types_and_preserves_the_copied_prefix() -> Result<()> {
    let jvm = create_test_jvm(Arc::new(TestRuntime::new(BTreeMap::new()))).await?;
    let descriptor = "(Ljava/lang/Object;ILjava/lang/Object;II)V";
    let bytes = jvm.instantiate_array("B", 1).await?;
    let ints = jvm.instantiate_array("I", 1).await?;
    let object = jvm.new_class("java/lang/Object", "()V", ()).await?;
    for source in [bytes, object.clone()] {
        let result: Result<()> = jvm
            .invoke_static("java/lang/System", "arraycopy", descriptor, (source, -1, ints.clone(), 0, 0))
            .await;
        let Err(JavaError::JavaException(exception)) = result else {
            panic!("an incompatible source must fail even for an empty range");
        };
        assert!(jvm.is_instance(&*exception, "java/lang/ArrayStoreException"));
    }

    let string = JavaLangString::from_rust_string(&jvm, "copied").await?;
    let mut source = jvm.instantiate_array("Ljava/lang/Object;", 3).await?;
    jvm.store_array(&mut source, 0, [string.clone(), object, string.clone()]).await?;
    let destination = jvm.instantiate_array("Ljava/lang/String;", 3).await?;
    for (offset, expected) in [(1, "java/lang/ArrayIndexOutOfBoundsException"), (0, "java/lang/ArrayStoreException")] {
        let result: Result<()> = jvm
            .invoke_static(
                "java/lang/System",
                "arraycopy",
                descriptor,
                (source.clone(), 0, destination.clone(), offset, 3),
            )
            .await;
        let Err(JavaError::JavaException(exception)) = result else {
            panic!("copy must throw {expected}");
        };
        assert!(jvm.is_instance(&*exception, expected));
        let values: Vec<ClassInstanceRef<String>> = jvm.load_array(&destination, 0, 3).await?;
        if offset == 0 {
            assert_eq!(values[0].identity(), string.identity());
        } else {
            assert!(values[0].is_null());
        }
        assert!(values[1].is_null() && values[2].is_null());
    }
    Ok(())
}

#[tokio::test]
async fn test_arraycopy_preserves_primitive_values() -> Result<()> {
    async fn check<T: bytemuck::NoUninit + ArrayElement + Send>(jvm: &Jvm, descriptor: &str, values: [T; 2]) -> Result<()> {
        let mut src = jvm.instantiate_array(descriptor, 2).await?;
        let dest = jvm.instantiate_array(descriptor, 2).await?;
        jvm.store_array(&mut src, 0, values).await?;
        jvm.invoke_static::<_, ()>(
            "java/lang/System",
            "arraycopy",
            "(Ljava/lang/Object;ILjava/lang/Object;II)V",
            (src, 0, dest.clone(), 0, 2),
        )
        .await?;
        let copied = jvm.load_array::<T>(&dest, 0, 2).await?;
        assert_eq!(bytemuck::cast_slice::<T, u8>(&copied), bytemuck::cast_slice::<T, u8>(&values));
        Ok(())
    }

    let jvm = create_test_jvm(Arc::new(TestRuntime::new(BTreeMap::new()))).await?;
    check(&jvm, "Z", [true, false]).await?;
    check(&jvm, "B", [i8::MIN, i8::MAX]).await?;
    check(&jvm, "C", [0xd800u16, u16::MAX]).await?;
    check(&jvm, "S", [i16::MIN, i16::MAX]).await?;
    check(&jvm, "I", [i32::MIN, i32::MAX]).await?;
    check(&jvm, "J", [i64::MIN, i64::MAX]).await?;
    check(&jvm, "F", [f32::from_bits(0xffc0_1234), -0.0]).await?;
    check(&jvm, "D", [f64::from_bits(0xfff8_0000_0000_1234), -0.0]).await
}

#[tokio::test]
async fn test_arraycopy_overlapping_int_ranges() -> Result<()> {
    let jvm = create_test_jvm(Arc::new(TestRuntime::new(BTreeMap::new()))).await?;
    let mut array = jvm.instantiate_array("I", 4).await?;
    jvm.store_array(&mut array, 0, [1, -2, 3, 4]).await?;
    for (from, to, expected) in [(0, 1, [1, 1, -2, 3]), (1, 0, [1, -2, 3, 3])] {
        jvm.invoke_static::<_, ()>(
            "java/lang/System",
            "arraycopy",
            "(Ljava/lang/Object;ILjava/lang/Object;II)V",
            (array.clone(), from, array.clone(), to, 3),
        )
        .await?;
        assert_eq!(jvm.load_array::<i32>(&array, 0, 4).await?, expected);
    }
    Ok(())
}

#[tokio::test]
async fn test_system_time_yield_and_exit_runtime_contract() -> Result<()> {
    let runtime = Arc::new(TestRuntime::new(BTreeMap::new()));
    let jvm = create_test_jvm(runtime.clone()).await?;

    let before = runtime.now();
    let now: i64 = jvm.invoke_static("java/lang/System", "currentTimeMillis", "()J", ()).await?;
    assert!(now >= before as i64);

    let _: () = jvm.invoke_static("java/lang/Thread", "yield", "()V", ()).await?;
    let _: () = jvm.invoke_static("java/lang/System", "exit", "(I)V", (17,)).await?;
    assert_eq!(runtime.exit_status(), Some(17));
    let _: () = jvm.invoke_static("java/lang/System", "exit", "(I)V", (i32::MIN,)).await?;
    assert_eq!(runtime.exit_status(), Some(i32::MIN));

    let runtime_instance: ClassInstanceRef<JavaRuntime> = jvm.invoke_static("java/lang/Runtime", "getRuntime", "()Ljava/lang/Runtime;", ()).await?;
    let _: () = jvm.invoke_virtual(&runtime_instance, "java/lang/Runtime", "exit", "(I)V", (23,)).await?;
    assert_eq!(runtime.exit_status(), Some(23));

    Ok(())
}

#[tokio::test]
async fn sys_01_to_06_descriptors_streams_properties_and_identity_hash() -> Result<()> {
    let system = System::as_proto();
    for (name, descriptor) in [
        ("identityHashCode", "(Ljava/lang/Object;)I"),
        ("setIn", "(Ljava/io/InputStream;)V"),
        ("setOut", "(Ljava/io/PrintStream;)V"),
        ("setErr", "(Ljava/io/PrintStream;)V"),
        ("getProperties", "()Ljava/util/Properties;"),
        ("getProperty", "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;"),
    ] {
        let method = system
            .methods
            .iter()
            .find(|method| method.name == name && method.descriptor == descriptor)
            .unwrap_or_else(|| panic!("missing java/lang/System.{name}{descriptor}"));
        assert!(method.access_flags.contains(MethodAccessFlags::PUBLIC | MethodAccessFlags::STATIC));
    }
    let input = system
        .fields
        .iter()
        .find(|field| field.name == "in" && field.descriptor == "Ljava/io/InputStream;")
        .expect("missing java/lang/System.in");
    assert!(
        input
            .access_flags
            .contains(FieldAccessFlags::PUBLIC | FieldAccessFlags::STATIC | FieldAccessFlags::FINAL)
    );

    let runtime = Arc::new(TestRuntime::new_with_stdin(BTreeMap::new(), vec![0x41, 0x42]));
    let jvm = create_test_jvm(runtime).await?;

    let stdin: ClassInstanceRef<InputStream> = jvm.get_static_field("java/lang/System", "in", "Ljava/io/InputStream;").await?;
    assert!(!stdin.is_null());
    assert_eq!(
        jvm.invoke_virtual::<_, i32>(&stdin, "java/io/InputStream", "read", "()I", ()).await?,
        0x41
    );

    let mut bytes = jvm.instantiate_array("B", 1).await?;
    jvm.store_array(&mut bytes, 0, [7i8]).await?;
    let replacement_in: ClassInstanceRef<InputStream> = jvm.new_class("java/io/ByteArrayInputStream", "([B)V", (bytes,)).await?.into();
    let _: () = jvm
        .invoke_static("java/lang/System", "setIn", "(Ljava/io/InputStream;)V", (replacement_in.clone(),))
        .await?;
    let stored_in: ClassInstanceRef<InputStream> = jvm.get_static_field("java/lang/System", "in", "Ljava/io/InputStream;").await?;
    assert_eq!(stored_in.identity(), replacement_in.identity());

    let output = jvm.new_class("java/io/ByteArrayOutputStream", "()V", ()).await?;
    let replacement_out: ClassInstanceRef<PrintStream> = jvm.new_class("java/io/PrintStream", "(Ljava/io/OutputStream;)V", (output,)).await?.into();
    let _: () = jvm
        .invoke_static("java/lang/System", "setOut", "(Ljava/io/PrintStream;)V", (replacement_out.clone(),))
        .await?;
    let stored_out: ClassInstanceRef<PrintStream> = jvm.get_static_field("java/lang/System", "out", "Ljava/io/PrintStream;").await?;
    assert_eq!(stored_out.identity(), replacement_out.identity());

    let _: () = jvm
        .invoke_static("java/lang/System", "setErr", "(Ljava/io/PrintStream;)V", (None,))
        .await?;
    let stored_err: ClassInstanceRef<PrintStream> = jvm.get_static_field("java/lang/System", "err", "Ljava/io/PrintStream;").await?;
    assert!(stored_err.is_null());

    let properties: ClassInstanceRef<Properties> = jvm
        .invoke_static("java/lang/System", "getProperties", "()Ljava/util/Properties;", ())
        .await?;
    let properties_again: ClassInstanceRef<Properties> = jvm
        .invoke_static("java/lang/System", "getProperties", "()Ljava/util/Properties;", ())
        .await?;
    assert_eq!(properties.identity(), properties_again.identity());

    let fallback = JavaLangString::from_rust_string(&jvm, "fallback").await?;
    let missing = JavaLangString::from_rust_string(&jvm, "missing").await?;
    let value: ClassInstanceRef<String> = jvm
        .invoke_static(
            "java/lang/System",
            "getProperty",
            "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            (missing, fallback.clone()),
        )
        .await?;
    assert_eq!(value.identity(), fallback.identity());

    let result: Result<ClassInstanceRef<String>> = jvm
        .invoke_static(
            "java/lang/System",
            "getProperty",
            "(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;",
            (None, fallback),
        )
        .await;
    let Err(JavaError::JavaException(exception)) = result else {
        panic!("System.getProperty(null, default) must throw NullPointerException");
    };
    assert!(jvm.is_instance(&*exception, "java/lang/NullPointerException"));

    let object: ClassInstanceRef<Object> = jvm.new_class("java/lang/Object", "()V", ()).await?.into();
    let object_hash: i32 = jvm.invoke_special(&object, "java/lang/Object", "hashCode", "()I", ()).await?;
    let identity_hash: i32 = jvm
        .invoke_static("java/lang/System", "identityHashCode", "(Ljava/lang/Object;)I", (object,))
        .await?;
    assert_eq!(identity_hash, object_hash);
    assert_eq!(
        jvm.invoke_static::<_, i32>(
            "java/lang/System",
            "identityHashCode",
            "(Ljava/lang/Object;)I",
            (ClassInstanceRef::<Object>::new(None),),
        )
        .await?,
        0
    );

    Ok(())
}

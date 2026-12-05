use alloc::{sync::Arc, vec};

use jvm::{ClassInstance, ClassInstanceRef, Result, runtime::JavaLangString};
use rustjava_runtime::classes::java::util::jar::JarFile;

use test_utils::test_jvm_filesystem;

#[tokio::test]
async fn test_jar_entry() -> Result<()> {
    let jar = include_bytes!("../../../../../../test-data/test.jar");
    let filesystem = [("test.jar".into(), jar.to_vec())].into_iter().collect();
    let jvm = test_jvm_filesystem(filesystem).await?;

    let url_spec = JavaLangString::from_rust_string(&jvm, "jar:file:test.jar!/test.txt").await?;
    let url = jvm.new_class("java/net/URL", "(Ljava/lang/String;)V", (url_spec,)).await?;

    let connection: Arc<dyn ClassInstance> = jvm
        .invoke_virtual(&url, &url.class_definition().name(), "openConnection", "()Ljava/net/URLConnection;", ())
        .await?;

    let stream: Arc<dyn ClassInstance> = jvm
        .invoke_virtual(
            &connection,
            &connection.class_definition().name(),
            "getInputStream",
            "()Ljava/io/InputStream;",
            (),
        )
        .await?;

    let buf = jvm.instantiate_array("B", 17).await?;
    let len: i32 = jvm
        .invoke_virtual(&stream, &stream.class_definition().name(), "read", "([B)I", (buf.clone(),))
        .await?;

    let mut data = vec![0; len as usize];
    buf.as_array_instance().unwrap().read(0, &mut data).unwrap();

    assert_eq!(data, b"test content\n");

    Ok(())
}

#[tokio::test]
async fn test_jar_file() -> Result<()> {
    let jar = include_bytes!("../../../../../../test-data/test.jar");
    let filesystem = [("test.jar".into(), jar.to_vec())].into_iter().collect();
    let jvm = test_jvm_filesystem(filesystem).await?;

    let url_spec = JavaLangString::from_rust_string(&jvm, "jar:file:test.jar!/").await?;
    let url = jvm.new_class("java/net/URL", "(Ljava/lang/String;)V", (url_spec,)).await?;

    let connection: Arc<dyn ClassInstance> = jvm
        .invoke_virtual(&url, &url.class_definition().name(), "openConnection", "()Ljava/net/URLConnection;", ())
        .await?;

    let attributes: Arc<dyn ClassInstance> = jvm
        .invoke_virtual(
            &connection,
            &connection.class_definition().name(),
            "getMainAttributes",
            "()Ljava/util/jar/Attributes;",
            (),
        )
        .await?;

    let key = JavaLangString::from_rust_string(&jvm, "Main-Class").await?;
    let value: Arc<dyn ClassInstance> = jvm
        .invoke_virtual(
            &attributes,
            &attributes.class_definition().name(),
            "getValue",
            "(Ljava/lang/String;)Ljava/lang/String;",
            (key,),
        )
        .await?;

    assert_eq!(JavaLangString::to_rust_string(&jvm, &value).await?, "JarTest");

    Ok(())
}

#[tokio::test]
async fn test_jar_cache() -> Result<()> {
    let jar = include_bytes!("../../../../../../test-data/test.jar");
    let filesystem = [("test.jar".into(), jar.to_vec())].into_iter().collect();
    let jvm = test_jvm_filesystem(filesystem).await?;

    let url_spec = JavaLangString::from_rust_string(&jvm, "jar:file:test.jar!/").await?;
    let url = jvm.new_class("java/net/URL", "(Ljava/lang/String;)V", (url_spec,)).await?;

    let connection: Arc<dyn ClassInstance> = jvm
        .invoke_virtual(&url, &url.class_definition().name(), "openConnection", "()Ljava/net/URLConnection;", ())
        .await?;

    let jar_file: Arc<dyn ClassInstance> = jvm
        .invoke_virtual(
            &connection,
            &connection.class_definition().name(),
            "getJarFile",
            "()Ljava/util/jar/JarFile;",
            (),
        )
        .await?;
    let jar_file2: ClassInstanceRef<JarFile> = jvm
        .invoke_virtual(
            &connection,
            &connection.class_definition().name(),
            "getJarFile",
            "()Ljava/util/jar/JarFile;",
            (),
        )
        .await?;

    let equals: bool = jvm
        .invoke_virtual(
            &jar_file,
            &jar_file.class_definition().name(),
            "equals",
            "(Ljava/lang/Object;)Z",
            (jar_file2,),
        )
        .await?;

    assert!(equals);

    Ok(())
}

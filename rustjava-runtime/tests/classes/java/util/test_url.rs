use std::sync::Arc;

use jvm::{ClassInstance, Result, runtime::JavaLangString};

use test_utils::test_jvm;

#[tokio::test]
async fn test_file_url() -> Result<()> {
    let jvm = test_jvm().await?;

    let url_spec = JavaLangString::from_rust_string(&jvm, "file:test.txt").await?;
    let url = jvm.new_class("java/net/URL", "(Ljava/lang/String;)V", (url_spec,)).await?;

    let protocol: Arc<dyn ClassInstance> = jvm
        .invoke_virtual(&url, &url.class_definition().name(), "getProtocol", "()Ljava/lang/String;", ())
        .await?;
    let host: Arc<dyn ClassInstance> = jvm
        .invoke_virtual(&url, &url.class_definition().name(), "getHost", "()Ljava/lang/String;", ())
        .await?;
    let port: i32 = jvm.invoke_virtual(&url, &url.class_definition().name(), "getPort", "()I", ()).await?;
    let file: Arc<dyn ClassInstance> = jvm
        .invoke_virtual(&url, &url.class_definition().name(), "getFile", "()Ljava/lang/String;", ())
        .await?;

    assert_eq!(JavaLangString::to_rust_string(&jvm, &protocol).await?, "file");
    assert_eq!(port, -1);
    assert_eq!(JavaLangString::to_rust_string(&jvm, &host).await?, "");
    assert_eq!(JavaLangString::to_rust_string(&jvm, &file).await?, "test.txt");

    Ok(())
}

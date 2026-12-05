use alloc::sync::Arc;

use crate::{Result, class_instance::ClassInstance, jvm::Jvm};

use super::JavaLangString;

pub struct JavaLangClassLoader;

impl JavaLangClassLoader {
    pub async fn get_system_class_loader(jvm: &Jvm) -> Result<Arc<dyn ClassInstance>> {
        let system_class_loader = jvm
            .invoke_static("java/lang/ClassLoader", "getSystemClassLoader", "()Ljava/lang/ClassLoader;", ())
            .await?;

        Ok(system_class_loader)
    }

    pub async fn load_class(jvm: &Jvm, this: &Arc<dyn ClassInstance>, class_name: &str) -> Result<Option<Arc<dyn ClassInstance>>> {
        let binary_name = class_name.replace('/', ".");
        let java_class_name = JavaLangString::from_rust_string(jvm, &binary_name).await?;

        let java_class: Option<Arc<dyn ClassInstance>> = jvm
            .invoke_virtual(
                this,
                "java/lang/ClassLoader",
                "loadClass",
                "(Ljava/lang/String;)Ljava/lang/Class;",
                (java_class_name,),
            )
            .await?;

        Ok(java_class)
    }

    pub async fn get_resource_as_stream(jvm: &Jvm, this: &Arc<dyn ClassInstance>, name: &str) -> Result<Option<Arc<dyn ClassInstance>>> {
        let java_name = JavaLangString::from_rust_string(jvm, name).await?;

        let java_resource: Option<Arc<dyn ClassInstance>> = jvm
            .invoke_virtual(
                this,
                "java/lang/ClassLoader",
                "getResourceAsStream",
                "(Ljava/lang/String;)Ljava/io/InputStream;",
                (java_name,),
            )
            .await?;

        Ok(java_resource)
    }
}

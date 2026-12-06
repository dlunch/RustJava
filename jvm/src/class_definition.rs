use alloc::{borrow::Cow, boxed::Box, string::String, sync::Arc, vec::Vec};
use core::fmt::Debug;

use jvm_types::ClassAccessFlags;

use crate::{ArrayClassDefinition, ClassInstance, Field, JavaValue, Jvm, Method, Result, as_any::AsAny};

/// A class, shared through `Arc` handles. The JVM identifies a class by its `name()`, never by its handle.
#[async_trait::async_trait]
pub trait ClassDefinition: Sync + Send + AsAny + Debug {
    fn name(&self) -> Cow<'_, str>;
    fn super_class_name(&self) -> Option<String>;
    fn interface_names(&self) -> Vec<String>;
    fn access_flags(&self) -> ClassAccessFlags;
    async fn instantiate(self: Arc<Self>, jvm: &Jvm) -> Result<Arc<dyn ClassInstance>>;
    async fn prepare(&self, jvm: &Jvm) -> Result<()>;
    fn method(&self, name: &str, descriptor: &str, is_static: bool) -> Option<Arc<dyn Method>>;
    fn field(&self, name: &str, descriptor: &str, is_static: bool) -> Option<Arc<dyn Field>>;
    fn fields(&self) -> Vec<Arc<dyn Field>>;
    fn get_static_field(&self, field: &dyn Field) -> Result<JavaValue>; // TODO do we need to split class? or rename classdefinition?
    fn put_static_field(&self, field: &dyn Field, value: JavaValue) -> Result<()>;
    fn into_array_class_definition(self: Arc<Self>) -> Option<Arc<dyn ArrayClassDefinition>> {
        None
    }
}

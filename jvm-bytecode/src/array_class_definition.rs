use alloc::{
    borrow::Cow,
    boxed::Box,
    string::{String, ToString},
    sync::Arc,
};
use core::fmt::{self, Debug, Formatter};

use jvm::{ArrayClassDefinition, ClassInstance, Jvm, Result};

use crate::array_class_instance::ArrayClassInstanceImpl;

pub struct ArrayClassDefinitionImpl {
    element_type_name: String,
}

impl ArrayClassDefinitionImpl {
    pub fn new(element_type_name: &str) -> Self {
        Self {
            element_type_name: element_type_name.to_string(),
        }
    }
}

#[async_trait::async_trait]
impl ArrayClassDefinition for ArrayClassDefinitionImpl {
    fn element_type_name(&self) -> Cow<'_, str> {
        (&self.element_type_name).into()
    }

    async fn instantiate_array(self: Arc<Self>, _: &Jvm, length: usize) -> Result<Arc<dyn ClassInstance>> {
        Ok(Arc::new(ArrayClassInstanceImpl::new(self, length)))
    }
}

impl Debug for ArrayClassDefinitionImpl {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "ArrayClass({})", self.element_type_name)
    }
}

use alloc::{boxed::Box, sync::Arc};
use core::{
    fmt::{self, Debug, Formatter},
    hash::{Hash, Hasher},
    ptr,
};

use parking_lot::RwLock;

use jvm::{ClassDefinition, ClassInstance, Field, JavaValue, Result};

use crate::{FieldImpl, class_definition::ClassDefinitionImpl};

pub struct ClassInstanceImpl {
    class: Arc<ClassDefinitionImpl>,
    // instance fields of the class hierarchy; a field's position is its slot in storage
    fields: Arc<[Arc<FieldImpl>]>,
    storage: RwLock<Box<[JavaValue]>>,
}

impl ClassInstanceImpl {
    pub fn new(class: Arc<ClassDefinitionImpl>) -> Self {
        let (fields, storage) = class.instance_layout();

        Self {
            class,
            fields,
            storage: RwLock::new(storage),
        }
    }
}

#[async_trait::async_trait]
impl ClassInstance for ClassInstanceImpl {
    fn destroy(&self) {
        for value in self.storage.write().iter_mut() {
            if let JavaValue::Object(reference) = value {
                *reference = None;
            }
        }
    }

    fn identity(&self) -> usize {
        self as *const Self as usize
    }

    fn shallow_clone(&self) -> Result<Arc<dyn ClassInstance>> {
        Ok(Arc::new(Self {
            class: self.class.clone(),
            fields: self.fields.clone(),
            storage: RwLock::new(self.storage.read().clone()),
        }))
    }

    fn class_definition(&self) -> Arc<dyn ClassDefinition> {
        self.class.clone()
    }

    fn equals(&self, other: &dyn ClassInstance) -> Result<bool> {
        let other = other.as_any().downcast_ref::<ClassInstanceImpl>();
        if other.is_none() {
            return Ok(false);
        }
        let other = other.unwrap();

        Ok(ptr::eq(self, other))
    }

    fn get_field(&self, field: &dyn Field) -> Result<JavaValue> {
        let field = field.as_any().downcast_ref::<FieldImpl>().unwrap();

        let slot = self.fields.iter().position(|x| **x == *field).unwrap();

        Ok(self.storage.read()[slot].clone())
    }

    fn put_field(&self, field: &dyn Field, value: JavaValue) -> Result<()> {
        let field = field.as_any().downcast_ref::<FieldImpl>().unwrap();

        let slot = self.fields.iter().position(|x| **x == *field).unwrap();
        self.storage.write()[slot] = value;

        Ok(())
    }
}

impl Hash for ClassInstanceImpl {
    fn hash<H: Hasher>(&self, state: &mut H) {
        ptr::hash(self, state);
    }
}

impl Debug for ClassInstanceImpl {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "ClassInstance({})", self.class.name())
    }
}

use alloc::sync::Arc;
use core::{
    fmt::{self, Debug, Formatter},
    marker::PhantomData,
    ops::Deref,
};

use dyn_hash::{DynHash, hash_trait_object};

use crate::{ArrayClassInstance, ClassDefinition, Field, Result, as_any::AsAny, value::JavaValue};

/// A Java object, shared through `Arc` handles and therefore mutated through `&self`.
///
/// The collector calls `destroy` once the object is unreachable, and a dropped `Jvm` calls it on objects that others still
/// refer to; that, not the last handle being dropped, is where an implementation releases storage it manages itself and the
/// handles it holds to other objects, which may form a cycle.
#[async_trait::async_trait]
pub trait ClassInstance: Sync + Send + AsAny + Debug + DynHash + 'static {
    fn destroy(&self);
    fn identity(&self) -> usize;
    fn shallow_clone(&self) -> Result<Arc<dyn ClassInstance>>;
    fn class_definition(&self) -> Arc<dyn ClassDefinition>;
    fn equals(&self, other: &dyn ClassInstance) -> Result<bool>;
    fn get_field(&self, field: &dyn Field) -> Result<JavaValue>;
    fn put_field(&self, field: &dyn Field, value: JavaValue) -> Result<()>;
    fn as_array_instance(&self) -> Option<&dyn ArrayClassInstance> {
        None
    }
}

pub trait AsClassInstance {
    fn as_class_instance(&self) -> &dyn ClassInstance;
}

impl<T: ClassInstance> AsClassInstance for T {
    fn as_class_instance(&self) -> &dyn ClassInstance {
        self
    }
}

impl AsClassInstance for dyn ClassInstance {
    fn as_class_instance(&self) -> &dyn ClassInstance {
        self
    }
}

impl AsClassInstance for Arc<dyn ClassInstance> {
    fn as_class_instance(&self) -> &dyn ClassInstance {
        self.as_ref()
    }
}

hash_trait_object!(ClassInstance);

impl Eq for dyn ClassInstance {}
impl PartialEq for dyn ClassInstance {
    fn eq(&self, other: &Self) -> bool {
        self.equals(other).unwrap()
    }
}

// array wrapper for ClassInstanceRef
pub struct Array<T>(PhantomData<T>);

// typesafe wrapper for ClassInstance
pub struct ClassInstanceRef<T> {
    pub instance: Option<Arc<dyn ClassInstance>>,
    _phantom: PhantomData<T>,
}

impl<T> ClassInstanceRef<T> {
    pub fn new(instance: Option<Arc<dyn ClassInstance>>) -> Self {
        Self {
            instance,
            _phantom: PhantomData,
        }
    }
}

impl<T> Clone for ClassInstanceRef<T> {
    fn clone(&self) -> Self {
        Self {
            instance: self.instance.clone(),
            _phantom: PhantomData,
        }
    }
}

impl<T> ClassInstanceRef<T> {
    pub fn is_null(&self) -> bool {
        self.instance.is_none()
    }
}

impl<T> Debug for ClassInstanceRef<T> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        if let Some(x) = &self.instance {
            write!(f, "{x:?}")
        } else {
            write!(f, "null")
        }
    }
}

impl<T> Deref for ClassInstanceRef<T> {
    type Target = Arc<dyn ClassInstance>;
    fn deref(&self) -> &Self::Target {
        self.instance.as_ref().unwrap()
    }
}

impl<T> AsClassInstance for ClassInstanceRef<T> {
    fn as_class_instance(&self) -> &dyn ClassInstance {
        self.instance.as_deref().unwrap()
    }
}

impl<T> From<ClassInstanceRef<T>> for JavaValue {
    fn from(value: ClassInstanceRef<T>) -> Self {
        value.instance.into()
    }
}

impl<T> From<Arc<dyn ClassInstance>> for ClassInstanceRef<T> {
    fn from(value: Arc<dyn ClassInstance>) -> Self {
        Self {
            instance: Some(value),
            _phantom: PhantomData,
        }
    }
}

impl<T> From<Option<Arc<dyn ClassInstance>>> for ClassInstanceRef<T> {
    fn from(value: Option<Arc<dyn ClassInstance>>) -> Self {
        Self {
            instance: value,
            _phantom: PhantomData,
        }
    }
}

impl<T> From<JavaValue> for ClassInstanceRef<T> {
    fn from(val: JavaValue) -> Self {
        ClassInstanceRef {
            instance: val.into(),
            _phantom: PhantomData,
        }
    }
}

impl<T> From<ClassInstanceRef<T>> for Arc<dyn ClassInstance> {
    fn from(value: ClassInstanceRef<T>) -> Self {
        value.instance.unwrap()
    }
}

impl<T> From<ClassInstanceRef<T>> for Option<Arc<dyn ClassInstance>> {
    fn from(value: ClassInstanceRef<T>) -> Self {
        value.instance
    }
}

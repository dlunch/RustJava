#![no_std]
extern crate alloc;

mod array_class_definition;
mod array_class_instance;
mod as_any;
mod class_definition;
mod class_instance;
mod class_loader;
mod error;
mod external_roots;
mod field;
mod garbage_collector;
mod global_ref;
mod invoke_arg;
mod jvm;
mod method;
mod monitor;
mod resolution_cache;
mod thread;
mod value;

pub mod runtime;

use alloc::boxed::Box;
use core::result;

pub type Result<T> = result::Result<T, error::JavaError>;

#[async_trait::async_trait]
pub trait JvmCallback: Sync + Send {
    async fn call(&self, jvm: &Jvm, args: Box<[JavaValue]>) -> Result<JavaValue>;
}

pub use self::{
    array_class_definition::ArrayClassDefinition,
    array_class_instance::{ArrayClassInstance, ArrayRawBuffer, ArrayRawBufferMut},
    class_definition::ClassDefinition,
    class_instance::{Array, AsClassInstance, ClassInstance, ClassInstanceRef},
    class_loader::BootstrapClassLoader,
    error::JavaError,
    external_roots::ExternalRoots,
    field::Field,
    global_ref::GlobalRef,
    jvm::{Jvm, NativeFrame, ResolvedField, ResolvedInstanceField, ResolvedMethod, ResolvedVirtualMethod},
    method::Method,
    monitor::{MonitorWait, MonitorWaitTimeout},
    value::{JavaChar, JavaValue},
};

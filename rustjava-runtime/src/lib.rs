#![no_std]
extern crate alloc;

mod charset;
pub mod classes;
mod loader;
mod runtime;

pub use self::{
    loader::{get_bootstrap_class_loader, get_runtime_class_proto},
    runtime::{File, FileDescriptorId, FileOpenOptions, FileSize, FileStat, FileType, IOError, IOResult, Runtime, SpawnCallback},
};

/// All invocations share the runtime service. Each pending invocation owns a handle and borrows the service only through shared references.
pub type RuntimeContext = alloc::sync::Arc<dyn runtime::Runtime>;
pub type RuntimeClassProto = jvm_class_proto::JavaClassProto<RuntimeContext>;

pub static RT_RUSTJAR: &str = "rt.rustjar";

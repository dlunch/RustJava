use alloc::{
    borrow::Cow,
    string::{String, ToString},
};
use core::ptr;

use classfile::FieldInfo;
use jvm::Field;
use jvm_class_proto::JavaFieldProto;
use jvm_types::FieldAccessFlags;

#[derive(Debug)]
pub struct FieldImpl {
    name: String,
    descriptor: String,
    access_flags: FieldAccessFlags,
}

// A field is one declaration that its class keeps in one `Arc`; slot lookups compare its address instead of names.
impl PartialEq for FieldImpl {
    fn eq(&self, other: &Self) -> bool {
        ptr::eq(self, other)
    }
}

impl Eq for FieldImpl {}

impl FieldImpl {
    pub fn new(name: &str, descriptor: &str, access_flags: FieldAccessFlags) -> Self {
        Self {
            name: name.to_string(),
            descriptor: descriptor.to_string(),
            access_flags,
        }
    }

    pub fn from_field_proto(proto: JavaFieldProto) -> Self {
        Self::new(&proto.name, &proto.descriptor, proto.access_flags)
    }

    pub fn from_field_info(field_info: FieldInfo) -> Self {
        Self::new(&field_info.name, &field_info.descriptor, field_info.access_flags)
    }
}

impl Field for FieldImpl {
    fn name(&self) -> Cow<'_, str> {
        (&self.name).into()
    }

    fn descriptor(&self) -> Cow<'_, str> {
        (&self.descriptor).into()
    }

    fn access_flags(&self) -> FieldAccessFlags {
        self.access_flags
    }
}

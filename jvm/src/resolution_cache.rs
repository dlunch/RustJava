use alloc::{borrow::Cow, sync::Arc};

use hashbrown::HashMap;
use parking_lot::RwLock;

use crate::jvm::{ResolvedField, ResolvedMethod, ResolvedVirtualMethod};

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
pub enum Lookup {
    Static,
    Instance,
    // invokespecial of <init>: constructors are not inherited (JVMS 6.5 invokespecial), so only the named class is searched
    Constructor,
}

// Key of a cached resolution. `receiver` is empty except for the method selected for a virtual call on an instance of
// that receiver class (JVMS 5.4.6). A lookup borrows its strings; a stored key owns them.
#[derive(Hash, PartialEq, Eq)]
pub struct MemberKey<'a> {
    pub lookup: Lookup,
    pub receiver: Cow<'a, str>,
    pub class: Cow<'a, str>,
    pub name: Cow<'a, str>,
    pub descriptor: Cow<'a, str>,
}

impl MemberKey<'_> {
    fn into_owned(self) -> MemberKey<'static> {
        MemberKey {
            lookup: self.lookup,
            receiver: self.receiver.into_owned().into(),
            class: self.class.into_owned().into(),
            name: self.name.into_owned().into(),
            descriptor: self.descriptor.into_owned().into(),
        }
    }
}

// Successful field and method resolutions, reused like resolved constant pool entries (JVMS 5.4.3). A successful resolution
// never changes: registered classes are never replaced, a class is registered after its superclass and superinterfaces,
// and definitions are immutable.
#[derive(Default)]
pub struct ResolutionCache {
    fields: RwLock<HashMap<MemberKey<'static>, Arc<ResolvedField>>>,
    methods: RwLock<HashMap<MemberKey<'static>, Arc<ResolvedMethod>>>,
    virtual_methods: RwLock<HashMap<MemberKey<'static>, Arc<ResolvedVirtualMethod>>>,
}

impl ResolutionCache {
    pub fn field(&self, key: &MemberKey) -> Option<Arc<ResolvedField>> {
        self.fields.read().get(key).cloned()
    }

    // Each insert keeps the first entry for a key and returns the entry kept, so every handed-out entry is the one the cache
    // owns; instruction slots hold entries weakly.
    pub fn insert_field(&self, key: MemberKey, resolved: Arc<ResolvedField>) -> Arc<ResolvedField> {
        self.fields.write().entry(key.into_owned()).or_insert(resolved).clone()
    }

    pub fn method(&self, key: &MemberKey) -> Option<Arc<ResolvedMethod>> {
        self.methods.read().get(key).cloned()
    }

    pub fn insert_method(&self, key: MemberKey, resolved: Arc<ResolvedMethod>) -> Arc<ResolvedMethod> {
        self.methods.write().entry(key.into_owned()).or_insert(resolved).clone()
    }

    pub fn virtual_method(&self, key: &MemberKey) -> Option<Arc<ResolvedVirtualMethod>> {
        self.virtual_methods.read().get(key).cloned()
    }

    pub fn insert_virtual_method(&self, key: MemberKey, resolved: Arc<ResolvedVirtualMethod>) -> Arc<ResolvedVirtualMethod> {
        self.virtual_methods.write().entry(key.into_owned()).or_insert(resolved).clone()
    }
}

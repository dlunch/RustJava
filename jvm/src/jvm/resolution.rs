use alloc::{borrow::Cow, boxed::Box, format, string::String, sync::Arc, vec::Vec};

use hashbrown::{HashMap, HashSet};
use parking_lot::RwLock;

use jvm_types::{FieldAccessFlags, MethodAccessFlags};

use crate::{ClassInstance, Field, Method, Result, class_loader::Class};

use super::Jvm;

/// A field one VM resolved, with its declaring class. The VM's resolution cache keeps it for the VM's lifetime; static field
/// accesses go through it, as they need the class.
pub struct ResolvedField {
    class: Class,
    field: Arc<dyn Field>,
}

/// An instance field one VM resolved. It holds only the field, which refers to no class.
pub struct ResolvedInstanceField(Arc<dyn Field>);

/// A method one VM resolved for invokestatic or invokespecial, or selected for a receiver. The VM keeps it for its lifetime,
/// and every frame executing it shares it.
pub struct ResolvedMethod {
    class: Class,
    method: Box<dyn Method>,
}

/// A method reference one VM resolved for invokevirtual; it becomes invocable only through `select_virtual_method`.
pub struct ResolvedVirtualMethod {
    resolved: Arc<ResolvedMethod>,
    // the symbolic reference keys selections as `invoke_virtual` does and names their errors
    class: String,
    name: String,
    descriptor: String,
}

impl ResolvedField {
    pub fn class(&self) -> &Class {
        &self.class
    }

    pub fn field(&self) -> &dyn Field {
        &*self.field
    }
}

impl ResolvedInstanceField {
    pub fn field(&self) -> &dyn Field {
        &*self.0
    }
}

impl ResolvedMethod {
    pub fn class(&self) -> &Class {
        &self.class
    }

    pub fn method(&self) -> &dyn Method {
        &*self.method
    }
}

#[derive(Clone, Copy, Hash, PartialEq, Eq)]
enum Lookup {
    Static,
    Instance,
    // invokespecial of <init>: constructors are not inherited (JVMS 6.5 invokespecial), so only the named class is searched
    Constructor,
}

// Key of a cached resolution. `receiver` is empty except for the method selected for a virtual call on an instance of
// that receiver class (JVMS 5.4.6). A lookup borrows its strings; a stored key owns them.
#[derive(Hash, PartialEq, Eq)]
struct MemberKey<'a> {
    lookup: Lookup,
    receiver: Cow<'a, str>,
    class: Cow<'a, str>,
    name: Cow<'a, str>,
    descriptor: Cow<'a, str>,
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
    fn field(&self, key: &MemberKey) -> Option<Arc<ResolvedField>> {
        self.fields.read().get(key).cloned()
    }

    // Each insert keeps the first entry for a key and returns the entry kept, so every handed-out entry is the one the cache
    // owns; instruction slots hold entries weakly.
    fn insert_field(&self, key: MemberKey, resolved: Arc<ResolvedField>) -> Arc<ResolvedField> {
        self.fields.write().entry(key.into_owned()).or_insert(resolved).clone()
    }

    fn method(&self, key: &MemberKey) -> Option<Arc<ResolvedMethod>> {
        self.methods.read().get(key).cloned()
    }

    // the method a virtual call already selected for this receiver class and symbolic reference (JVMS 5.4.6)
    pub fn selected_method(&self, receiver: &str, class_name: &str, name: &str, descriptor: &str) -> Option<Arc<ResolvedMethod>> {
        self.method(&MemberKey {
            lookup: Lookup::Instance,
            receiver: receiver.into(),
            class: class_name.into(),
            name: name.into(),
            descriptor: descriptor.into(),
        })
    }

    fn insert_method(&self, key: MemberKey, resolved: Arc<ResolvedMethod>) -> Arc<ResolvedMethod> {
        self.methods.write().entry(key.into_owned()).or_insert(resolved).clone()
    }

    fn virtual_method(&self, key: &MemberKey) -> Option<Arc<ResolvedVirtualMethod>> {
        self.virtual_methods.read().get(key).cloned()
    }

    // <clinit> is kept like a static method resolved against its own class, under that class's own key
    pub fn initializer(&self, class: &Class) -> Option<Arc<ResolvedMethod>> {
        let method = class.definition.method("<clinit>", "()V", true)?;
        let key = MemberKey {
            lookup: Lookup::Static,
            receiver: "".into(),
            class: class.definition.name(),
            name: "<clinit>".into(),
            descriptor: "()V".into(),
        };

        Some(self.insert_method(
            key,
            Arc::new(ResolvedMethod {
                class: class.clone(),
                method,
            }),
        ))
    }

    fn insert_virtual_method(&self, key: MemberKey, resolved: Arc<ResolvedVirtualMethod>) -> Arc<ResolvedVirtualMethod> {
        self.virtual_methods.write().entry(key.into_owned()).or_insert(resolved).clone()
    }
}

impl Jvm {
    /// Resolves a field reference for getfield and putfield, raising its linkage errors (JVMS 6.5 getfield).
    /// Callers may keep the result and access the field through it; only a successful resolution is reusable (JVMS 5.4.3).
    pub fn resolve_field_ref(&self, class_name: &str, name: &str, descriptor: &str) -> impl Future<Output = Result<ResolvedInstanceField>> {
        self.resolve_field_entry(class_name, name, descriptor, false, |resolved| {
            ResolvedInstanceField(resolved.field.clone())
        })
    }

    /// Resolves a field reference for getstatic and putstatic, raising its linkage errors (JVMS 6.5 getstatic).
    /// Callers may keep the result and access the field through it; only a successful resolution is reusable (JVMS 5.4.3).
    pub fn resolve_static_field_ref(&self, class_name: &str, name: &str, descriptor: &str) -> impl Future<Output = Result<Arc<ResolvedField>>> {
        self.resolve_field_entry(class_name, name, descriptor, true, |resolved| resolved)
    }

    // `handle` wraps the entry in the public handle type, so the public resolvers need no async layer of their own
    async fn resolve_field_entry<T>(
        &self,
        class_name: &str,
        name: &str,
        descriptor: &str,
        is_static: bool,
        handle: fn(Arc<ResolvedField>) -> T,
    ) -> Result<T> {
        let key = MemberKey {
            lookup: if is_static { Lookup::Static } else { Lookup::Instance },
            receiver: "".into(),
            class: class_name.into(),
            name: name.into(),
            descriptor: descriptor.into(),
        };
        let resolved = match self.inner.resolution_cache.field(&key) {
            Some(resolved) => resolved,
            None => {
                let class = self.resolve_class(class_name).await?;
                let Some((class, field)) = self.resolve_field(&class, name, descriptor, is_static) else {
                    return Err(self
                        .exception("java/lang/NoSuchFieldError", &format!("{class_name}.{name}:{descriptor}"))
                        .await);
                };
                self.inner
                    .resolution_cache
                    .insert_field(key, Arc::new(ResolvedField { class, field: field.into() }))
            }
        };
        if resolved.field.access_flags().contains(FieldAccessFlags::STATIC) != is_static {
            return Err(self
                .exception("java/lang/IncompatibleClassChangeError", &format!("{class_name}.{name}:{descriptor}"))
                .await);
        }

        Ok(handle(resolved))
    }

    /// Resolves a method reference for invokestatic, raising its linkage errors (JVMS 6.5 invokestatic).
    /// Callers may keep the result and invoke it through `invoke_resolved`; only a successful resolution is reusable (JVMS 5.4.3).
    pub async fn resolve_static_method(&self, class_name: &str, name: &str, descriptor: &str) -> Result<Arc<ResolvedMethod>> {
        let Some(resolved) = self.resolve_method_ref(class_name, name, descriptor, Lookup::Static).await? else {
            tracing::error!("No such method: {class_name}.{name}:{descriptor}");
            return Err(self
                .exception("java/lang/NoSuchMethodError", &format!("{class_name}.{name}:{descriptor}"))
                .await);
        };
        if !resolved.method.access_flags().contains(MethodAccessFlags::STATIC) {
            return Err(self
                .exception("java/lang/IncompatibleClassChangeError", &format!("{class_name}.{name}:{descriptor}"))
                .await);
        }

        Ok(resolved)
    }

    /// Resolves a method reference for invokespecial, raising its linkage errors (JVMS 6.5 invokespecial).
    /// Callers may keep the result and invoke it through `invoke_resolved`.
    pub async fn resolve_special_method(&self, class_name: &str, name: &str, descriptor: &str) -> Result<Arc<ResolvedMethod>> {
        let lookup = if name == "<init>" { Lookup::Constructor } else { Lookup::Instance };
        let Some(resolved) = self.resolve_method_ref(class_name, name, descriptor, lookup).await? else {
            return Err(self
                .exception("java/lang/NoSuchMethodError", &format!("{class_name}.{name}:{descriptor}"))
                .await);
        };
        if resolved.method.access_flags().contains(MethodAccessFlags::STATIC) {
            return Err(self
                .exception("java/lang/IncompatibleClassChangeError", &format!("{class_name}.{name}:{descriptor}"))
                .await);
        }
        if resolved.method.access_flags().contains(MethodAccessFlags::ABSTRACT) {
            return Err(self
                .exception("java/lang/AbstractMethodError", &format!("{class_name}.{name}:{descriptor}"))
                .await);
        }

        Ok(resolved)
    }

    /// Resolves a method reference for invokevirtual, raising its linkage errors (JVMS 6.5 invokevirtual).
    /// Callers may keep the result; `select_virtual_method` turns it into the method to invoke on a receiver.
    pub async fn resolve_virtual_method(&self, class_name: &str, name: &str, descriptor: &str) -> Result<Arc<ResolvedVirtualMethod>> {
        let key = MemberKey {
            lookup: Lookup::Instance,
            receiver: "".into(),
            class: class_name.into(),
            name: name.into(),
            descriptor: descriptor.into(),
        };
        if let Some(resolved) = self.inner.resolution_cache.virtual_method(&key) {
            return Ok(resolved);
        }

        let Some(resolved) = self.resolve_method_ref(class_name, name, descriptor, Lookup::Instance).await? else {
            tracing::error!("No such method: {class_name}.{name}:{descriptor}");
            return Err(self
                .exception("java/lang/NoSuchMethodError", &format!("{class_name}.{name}:{descriptor}"))
                .await);
        };
        if resolved.method.access_flags().contains(MethodAccessFlags::STATIC) {
            return Err(self
                .exception("java/lang/IncompatibleClassChangeError", &format!("{class_name}.{name}:{descriptor}"))
                .await);
        }

        let resolved = ResolvedVirtualMethod {
            resolved,
            class: class_name.into(),
            name: name.into(),
            descriptor: descriptor.into(),
        };
        Ok(self.inner.resolution_cache.insert_virtual_method(key, Arc::new(resolved)))
    }

    /// Selects the method a resolved virtual method invokes on the receiver (JVMS 5.4.6).
    pub async fn select_virtual_method(&self, receiver: &dyn ClassInstance, method: &ResolvedVirtualMethod) -> Result<Arc<ResolvedMethod>> {
        let ResolvedVirtualMethod {
            resolved,
            class: class_name,
            name,
            descriptor,
        } = method;
        // the selection for a receiver class is cached per receiver class
        let receiver_definition = receiver.class_definition();
        let key = MemberKey {
            lookup: Lookup::Instance,
            receiver: receiver_definition.name(),
            class: class_name.into(),
            name: name.into(),
            descriptor: descriptor.into(),
        };
        if let Some(selected) = self.inner.resolution_cache.method(&key) {
            return Ok(selected);
        }

        let mut class = self.get_class(&key.receiver);
        let mut selected = None;
        while let Some(candidate_class) = class {
            if let Some(candidate_method) = candidate_class.definition.method(name, descriptor, false)
                && self.method_overrides(&candidate_class, &*candidate_method, &resolved.class, &*resolved.method)
            {
                selected = Some(ResolvedMethod {
                    class: candidate_class,
                    method: candidate_method,
                });
                break;
            }

            class = candidate_class
                .definition
                .super_class_name()
                .and_then(|super_class| self.get_class(&super_class));
        }

        let Some(selected) = selected.filter(|selected| !selected.method.access_flags().contains(MethodAccessFlags::ABSTRACT)) else {
            return Err(self
                .exception("java/lang/AbstractMethodError", &format!("{class_name}.{name}:{descriptor}"))
                .await);
        };

        Ok(self.inner.resolution_cache.insert_method(key, Arc::new(selected)))
    }

    // JVMS 5.4.3.2 field resolution: search the class, then its superinterfaces, then its superclass.
    // Matching is by name and descriptor only; the caller checks static-ness afterwards.
    fn resolve_field(&self, class: &Class, name: &str, descriptor: &str, expected_static: bool) -> Option<(Class, Box<dyn Field>)> {
        if let Some(field) = class
            .definition
            .field(name, descriptor, expected_static)
            .or_else(|| class.definition.field(name, descriptor, !expected_static))
        {
            return Some((class.clone(), field));
        }

        for interface in class.definition.interface_names() {
            if let Some(interface_class) = self.get_class(&interface)
                && let Some(found) = self.resolve_field(&interface_class, name, descriptor, expected_static)
            {
                return Some(found);
            }
        }

        let super_class = self.get_class(&class.definition.super_class_name()?)?;
        self.resolve_field(&super_class, name, descriptor, expected_static)
    }

    // Resolves a method symbolic reference once; later invocations reuse the result like a resolved constant pool entry (JVMS 5.4.3).
    async fn resolve_method_ref(&self, class_name: &str, name: &str, descriptor: &str, lookup: Lookup) -> Result<Option<Arc<ResolvedMethod>>> {
        let key = MemberKey {
            lookup,
            receiver: "".into(),
            class: class_name.into(),
            name: name.into(),
            descriptor: descriptor.into(),
        };
        if let Some(resolved) = self.inner.resolution_cache.method(&key) {
            return Ok(Some(resolved));
        }

        let class = self.resolve_class(class_name).await?;
        let resolved = match lookup {
            Lookup::Constructor => class.definition.method(name, descriptor, false).map(|method| (class, method)),
            Lookup::Static | Lookup::Instance => self.resolve_method(&class, name, descriptor, lookup == Lookup::Static),
        };
        let Some((class, method)) = resolved else {
            return Ok(None);
        };

        Ok(Some(
            self.inner.resolution_cache.insert_method(key, Arc::new(ResolvedMethod { class, method })),
        ))
    }

    // JVMS 5.4.3.3 method resolution searches the class hierarchy before inherited interface methods.
    fn resolve_method(&self, class: &Class, name: &str, descriptor: &str, expected_static: bool) -> Option<(Class, Box<dyn Method>)> {
        let mut candidate = Some(class.clone());
        while let Some(current) = candidate {
            if let Some(method) = current
                .definition
                .method(name, descriptor, expected_static)
                .or_else(|| current.definition.method(name, descriptor, !expected_static))
            {
                return Some((current, method));
            }

            candidate = current.definition.super_class_name().and_then(|super_class| self.get_class(&super_class));
        }

        // superinterfaces are gathered only once the class chain misses, so inherited class methods do not clone interface names
        let mut interfaces = Vec::new();
        let mut candidate = Some(class.clone());
        while let Some(current) = candidate {
            interfaces.extend(current.definition.interface_names());
            candidate = current.definition.super_class_name().and_then(|super_class| self.get_class(&super_class));
        }

        let mut visited = HashSet::new();
        let mut candidates: Vec<(Class, Box<dyn Method>)> = Vec::new();
        while let Some(interface_name) = interfaces.pop() {
            if !visited.insert(interface_name.clone()) {
                continue;
            }
            let interface = self.get_class(&interface_name)?;
            interfaces.extend(interface.definition.interface_names());
            if let Some(method) = interface.definition.method(name, descriptor, false)
                && !method.access_flags().contains(MethodAccessFlags::PRIVATE)
            {
                if candidates
                    .iter()
                    .any(|(candidate, _)| self.is_inherited_from(&*candidate.definition, &interface_name))
                {
                    continue;
                }
                // Keep only declarations not overridden by a more specific interface.
                candidates.retain(|(candidate, _)| !self.is_inherited_from(&*interface.definition, &candidate.definition.name()));
                candidates.push((interface, method));
            }
        }

        let mut concrete = candidates
            .iter()
            .enumerate()
            .filter(|(_, (_, method))| !method.access_flags().contains(MethodAccessFlags::ABSTRACT));
        if let Some((index, _)) = concrete.next()
            && concrete.next().is_none()
        {
            return Some(candidates.swap_remove(index));
        }

        candidates.into_iter().next()
    }

    fn method_overrides(&self, candidate_class: &Class, candidate_method: &dyn Method, resolved_class: &Class, resolved_method: &dyn Method) -> bool {
        if candidate_class.definition.name() == resolved_class.definition.name() {
            return true;
        }
        if !self.is_inherited_from(&*candidate_class.definition, &resolved_class.definition.name())
            || candidate_method
                .access_flags()
                .intersects(MethodAccessFlags::PRIVATE | MethodAccessFlags::STATIC)
        {
            return false;
        }

        let resolved_access = resolved_method.access_flags();
        if resolved_access.intersects(MethodAccessFlags::PUBLIC | MethodAccessFlags::PROTECTED) {
            return true;
        }
        if resolved_access.contains(MethodAccessFlags::PRIVATE) {
            return false;
        }
        if candidate_class.is_same_runtime_package(resolved_class) {
            return true;
        }

        // JVMS 5.4.5 also permits an override inherited through an intermediate method that overrides the package-private declaration.
        let mut super_class = candidate_class
            .definition
            .super_class_name()
            .and_then(|class_name| self.get_class(&class_name));
        while let Some(intermediate_class) = super_class {
            if intermediate_class.definition.name() == resolved_class.definition.name() {
                break;
            }
            if let Some(intermediate_method) = intermediate_class
                .definition
                .method(&resolved_method.name(), &resolved_method.descriptor(), false)
                && self.method_overrides(candidate_class, candidate_method, &intermediate_class, &*intermediate_method)
                && self.method_overrides(&intermediate_class, &*intermediate_method, resolved_class, resolved_method)
            {
                return true;
            }
            super_class = intermediate_class
                .definition
                .super_class_name()
                .and_then(|class_name| self.get_class(&class_name));
        }

        false
    }
}

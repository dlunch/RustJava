use alloc::{
    borrow::Cow,
    boxed::Box,
    string::{String, ToString},
    sync::Arc,
    vec::Vec,
};
use core::fmt::{self, Debug, Formatter};

use parking_lot::RwLock;

use classfile::{AttributeInfo, ClassInfo, ConstantPoolReference};
use jvm::{ClassDefinition, ClassInstance, Field, JavaValue, Jvm, Method, Result};
use jvm_class_proto::JavaClassProto;
use jvm_types::{ClassAccessFlags, FieldAccessFlags, JavaType, MethodAccessFlags};

use crate::{ClassDefinitionError, class_instance::ClassInstanceImpl, field::FieldImpl, method::MethodImpl, verifier};

pub struct ClassDefinitionImpl {
    name: String,
    super_class_name: Option<String>,
    interfaces: Vec<String>,
    access_flags: ClassAccessFlags,
    methods: Vec<Arc<MethodImpl>>,
    fields: Vec<Arc<FieldImpl>>,
    constant_values: Vec<(Arc<FieldImpl>, ConstantPoolReference)>,
    // one slot per declared field, in declaration order
    storage: RwLock<Box<[JavaValue]>>,
    // instance fields of the whole class hierarchy with their default values; needs the superclasses, so laid out at preparation
    instance_layout: RwLock<InstanceLayout>,
}

pub(crate) type InstanceLayout = (Arc<[Arc<FieldImpl>]>, Box<[JavaValue]>);

impl ClassDefinitionImpl {
    pub fn new(
        name: &str,
        super_class_name: Option<String>,
        interfaces: Vec<String>,
        access_flags: ClassAccessFlags,
        methods: Vec<Arc<MethodImpl>>,
        fields: Vec<Arc<FieldImpl>>,
    ) -> Self {
        Self::with_constant_values(name, super_class_name, interfaces, access_flags, methods, fields, Vec::new())
    }

    #[allow(clippy::too_many_arguments)]
    fn with_constant_values(
        name: &str,
        super_class_name: Option<String>,
        interfaces: Vec<String>,
        access_flags: ClassAccessFlags,
        methods: Vec<Arc<MethodImpl>>,
        fields: Vec<Arc<FieldImpl>>,
        constant_values: Vec<(Arc<FieldImpl>, ConstantPoolReference)>,
    ) -> Self {
        let storage = fields
            .iter()
            .map(|field| JavaValue::default_of(&JavaType::parse(&field.descriptor())))
            .collect();

        Self {
            name: name.to_string(),
            super_class_name,
            interfaces,
            access_flags,
            methods,
            fields,
            constant_values,
            storage: RwLock::new(storage),
            instance_layout: RwLock::new(InstanceLayout::default()),
        }
    }

    pub fn from_class_proto<C>(proto: JavaClassProto<C>, context: C) -> Self
    where
        C: Clone + Sync + Send + 'static,
    {
        let methods = proto
            .methods
            .into_iter()
            .map(|x| Arc::new(MethodImpl::from_method_proto(x, context.clone())))
            .collect::<Vec<_>>();

        let fields = proto
            .fields
            .into_iter()
            .map(|x| Arc::new(FieldImpl::from_field_proto(x)))
            .collect::<Vec<_>>();

        let interfaces = proto.interfaces.into_iter().map(|x| x.to_string()).collect();

        Self::new(
            proto.name,
            proto.parent_class.map(|x| x.to_string()),
            interfaces,
            proto.access_flags,
            methods,
            fields,
        )
    }

    pub fn from_classfile(data: &[u8]) -> core::result::Result<Self, ClassDefinitionError> {
        let class = ClassInfo::parse(data)?;
        verifier::verify(&class)?;

        let mut constant_values = Vec::new();
        let fields = class
            .fields
            .into_iter()
            .map(|field_info| {
                let constant = field_info.attributes.iter().find_map(|x| match x {
                    AttributeInfo::ConstantValue(value) => Some(value.clone()),
                    _ => None,
                });

                let field = Arc::new(FieldImpl::from_field_info(field_info));
                if let Some(x) = constant
                    && field.access_flags().contains(FieldAccessFlags::STATIC)
                {
                    constant_values.push((field.clone(), x));
                }

                field
            })
            .collect::<Vec<_>>();

        let methods = class
            .methods
            .into_iter()
            .map(|x| Arc::new(MethodImpl::from_method_info(x)))
            .collect::<Vec<_>>();

        let interfaces = class.interfaces.into_iter().map(|x| x.to_string()).collect();

        Ok(Self::with_constant_values(
            &class.this_class,
            class.super_class.map(|x| x.to_string()),
            interfaces,
            class.access_flags,
            methods,
            fields,
            constant_values,
        ))
    }

    pub fn fields(&self) -> &[Arc<FieldImpl>] {
        &self.fields
    }

    pub(crate) fn instance_layout(&self) -> InstanceLayout {
        self.instance_layout.read().clone()
    }
}

#[async_trait::async_trait]
impl ClassDefinition for ClassDefinitionImpl {
    fn name(&self) -> Cow<'_, str> {
        (&self.name).into()
    }

    fn super_class_name(&self) -> Option<String> {
        self.super_class_name.as_ref().map(|x| x.to_string())
    }

    fn interface_names(&self) -> Vec<String> {
        self.interfaces.clone()
    }

    fn access_flags(&self) -> ClassAccessFlags {
        self.access_flags
    }

    async fn instantiate(self: Arc<Self>, _: &Jvm) -> Result<Arc<dyn ClassInstance>> {
        Ok(Arc::new(ClassInstanceImpl::new(self)))
    }

    async fn prepare(&self, jvm: &Jvm) -> Result<()> {
        let mut fields = Vec::new();
        let mut super_class = None;
        loop {
            let class = super_class.as_deref().unwrap_or(self as &dyn ClassDefinition);
            // fields of other ClassDefinition implementations cannot be stored in a ClassInstanceImpl
            if let Some(class) = class.as_any().downcast_ref::<ClassDefinitionImpl>() {
                fields.extend(
                    class
                        .fields()
                        .iter()
                        .filter(|field| !field.access_flags().contains(FieldAccessFlags::STATIC))
                        .cloned(),
                );
            }
            let Some(name) = class.super_class_name() else {
                break;
            };
            super_class = Some(jvm.get_class(&name).unwrap().definition);
        }
        let defaults = fields
            .iter()
            .map(|field| JavaValue::default_of(&JavaType::parse(&field.descriptor())))
            .collect();

        *self.instance_layout.write() = (fields.into(), defaults);

        for (field, constant) in &self.constant_values {
            let value = match constant {
                ConstantPoolReference::Integer(x) => match field.descriptor().as_ref() {
                    "Z" => JavaValue::Boolean(*x != 0),
                    "B" => JavaValue::Byte(*x as i8),
                    "C" => JavaValue::Char(*x as u16),
                    "S" => JavaValue::Short(*x as i16),
                    _ => JavaValue::Int(*x),
                },
                ConstantPoolReference::Long(x) => JavaValue::Long(*x),
                ConstantPoolReference::Float(x) => JavaValue::Float(*x),
                ConstantPoolReference::Double(x) => JavaValue::Double(*x),
                ConstantPoolReference::String(x) => JavaValue::Object(Some(jvm.intern_string(x).await?)),
                _ => continue,
            };

            let slot = self.fields.iter().position(|x| x == field).unwrap();
            self.storage.write()[slot] = value;
        }

        Ok(())
    }

    fn method(&self, name: &str, descriptor: &str, is_static: bool) -> Option<Arc<dyn Method>> {
        self.methods
            .iter()
            .find(|&method| {
                method.name() == name && method.descriptor() == descriptor && method.access_flags().contains(MethodAccessFlags::STATIC) == is_static
            })
            .map(|x| x.clone() as Arc<dyn Method>)
    }

    fn field(&self, name: &str, descriptor: &str, is_static: bool) -> Option<Arc<dyn Field>> {
        self.fields
            .iter()
            .find(|&field| {
                field.name() == name && field.descriptor() == descriptor && field.access_flags().contains(FieldAccessFlags::STATIC) == is_static
            })
            .map(|x| x.clone() as Arc<dyn Field>)
    }

    fn fields(&self) -> Vec<Arc<dyn Field>> {
        self.fields.iter().map(|x| x.clone() as Arc<dyn Field>).collect()
    }

    fn get_static_field(&self, field: &dyn Field) -> Result<JavaValue> {
        let field = field.as_any().downcast_ref::<FieldImpl>().unwrap();

        let slot = self.fields.iter().position(|x| **x == *field).unwrap();

        Ok(self.storage.read()[slot].clone())
    }

    fn put_static_field(&self, field: &dyn Field, value: JavaValue) -> Result<()> {
        let field = field.as_any().downcast_ref::<FieldImpl>().unwrap();

        let slot = self.fields.iter().position(|x| **x == *field).unwrap();
        self.storage.write()[slot] = value;

        Ok(())
    }
}

impl Debug for ClassDefinitionImpl {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "Class({})", self.name())
    }
}

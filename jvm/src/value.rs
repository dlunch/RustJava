use alloc::sync::Arc;

use jvm_types::JavaType;

use crate::class_instance::ClassInstance;

pub type JavaChar = u16;

#[derive(Debug, Clone)]
pub enum JavaValue {
    Void,
    Boolean(bool),
    Byte(i8),
    Char(JavaChar),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    Object(Option<Arc<dyn ClassInstance>>),
}

impl JavaValue {
    // the value a field or array element of this type holds until it is assigned
    pub fn default_of(r#type: &JavaType) -> Self {
        match r#type {
            JavaType::Void => panic!("Cannot create default value for void"),
            JavaType::Boolean => Self::Boolean(false),
            JavaType::Byte => Self::Byte(0),
            JavaType::Char => Self::Char(0),
            JavaType::Short => Self::Short(0),
            JavaType::Int => Self::Int(0),
            JavaType::Long => Self::Long(0),
            JavaType::Float => Self::Float(0.0),
            JavaType::Double => Self::Double(0.0),
            JavaType::Class(_) | JavaType::Array(_) => Self::Object(None),
            JavaType::Method(_, _) => panic!("Cannot create default value for method"),
        }
    }
}

impl From<JavaValue> for bool {
    #[inline]
    fn from(x: JavaValue) -> Self {
        match x {
            JavaValue::Boolean(x) => x,
            _ => panic!("Expected boolean, got {:?}", x),
        }
    }
}

impl From<JavaValue> for i8 {
    #[inline]
    fn from(x: JavaValue) -> Self {
        match x {
            JavaValue::Byte(x) => x,
            _ => panic!("Expected byte, got {:?}", x),
        }
    }
}

impl From<JavaValue> for JavaChar {
    #[inline]
    fn from(x: JavaValue) -> Self {
        match x {
            JavaValue::Char(x) => x,
            _ => panic!("Expected char, got {:?}", x),
        }
    }
}

impl From<JavaValue> for i16 {
    #[inline]
    fn from(x: JavaValue) -> Self {
        match x {
            JavaValue::Short(x) => x,
            _ => panic!("Expected short, got {:?}", x),
        }
    }
}

impl From<JavaValue> for i32 {
    #[inline]
    fn from(x: JavaValue) -> Self {
        match x {
            JavaValue::Int(x) => x,
            _ => panic!("Expected int, got {:?}", x),
        }
    }
}

impl From<JavaValue> for i64 {
    #[inline]
    fn from(x: JavaValue) -> Self {
        match x {
            JavaValue::Long(x) => x,
            _ => panic!("Expected long, got {:?}", x),
        }
    }
}

impl From<JavaValue> for f32 {
    #[inline]
    fn from(x: JavaValue) -> Self {
        match x {
            JavaValue::Float(x) => x,
            _ => panic!("Expected float, got {:?}", x),
        }
    }
}

impl From<JavaValue> for f64 {
    #[inline]
    fn from(x: JavaValue) -> Self {
        match x {
            JavaValue::Double(x) => x,
            _ => panic!("Expected double, got {:?}", x),
        }
    }
}

impl<'a> From<&'a JavaValue> for &'a Option<Arc<dyn ClassInstance>> {
    #[inline]
    fn from(x: &'a JavaValue) -> Self {
        match x {
            JavaValue::Object(x) => x,
            _ => panic!("Expected object, got {:?}", x),
        }
    }
}

impl From<JavaValue> for Option<Arc<dyn ClassInstance>> {
    #[inline]
    fn from(x: JavaValue) -> Self {
        match x {
            JavaValue::Object(x) => x,
            _ => panic!("Expected object, got {:?}", x),
        }
    }
}

impl From<JavaValue> for Arc<dyn ClassInstance> {
    #[inline]
    fn from(x: JavaValue) -> Self {
        match x {
            JavaValue::Object(x) => x.unwrap(),
            _ => panic!("Expected object, got {:?}", x),
        }
    }
}

impl From<JavaValue> for () {
    #[inline]
    fn from(x: JavaValue) -> Self {
        match x {
            JavaValue::Void => (),
            _ => panic!("Expected void, got {:?}", x),
        }
    }
}

impl From<bool> for JavaValue {
    #[inline]
    fn from(x: bool) -> Self {
        JavaValue::Boolean(x)
    }
}

impl From<i8> for JavaValue {
    #[inline]
    fn from(x: i8) -> Self {
        JavaValue::Byte(x)
    }
}

impl From<JavaChar> for JavaValue {
    #[inline]
    fn from(x: JavaChar) -> Self {
        JavaValue::Char(x)
    }
}

impl From<i16> for JavaValue {
    #[inline]
    fn from(x: i16) -> Self {
        JavaValue::Short(x)
    }
}

impl From<i32> for JavaValue {
    #[inline]
    fn from(x: i32) -> Self {
        JavaValue::Int(x)
    }
}

impl From<i64> for JavaValue {
    #[inline]
    fn from(x: i64) -> Self {
        JavaValue::Long(x)
    }
}

impl From<f32> for JavaValue {
    #[inline]
    fn from(x: f32) -> Self {
        JavaValue::Float(x)
    }
}

impl From<f64> for JavaValue {
    #[inline]
    fn from(x: f64) -> Self {
        JavaValue::Double(x)
    }
}

impl From<Arc<dyn ClassInstance>> for JavaValue {
    #[inline]
    fn from(x: Arc<dyn ClassInstance>) -> Self {
        JavaValue::Object(Some(x))
    }
}

impl From<Option<Arc<dyn ClassInstance>>> for JavaValue {
    #[inline]
    fn from(x: Option<Arc<dyn ClassInstance>>) -> Self {
        JavaValue::Object(x)
    }
}

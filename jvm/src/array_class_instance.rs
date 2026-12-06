use alloc::{boxed::Box, vec, vec::Vec};

use jvm_types::JavaType;

use crate::{
    Result,
    class_instance::{ClassInstance, ClassInstanceRef},
    value::JavaValue,
};

/// A Rust element type accepted by the JVM's typed array operations.
pub trait ArrayElement: From<JavaValue> {
    /// The lossless representation collected for a store: the primitive itself or a tagged JavaValue.
    type Stored: ArrayElement + Into<JavaValue> + From<Self> + Send;

    /// Return the requested range for a matching primitive component. Return None for the JVM to load and root tagged values.
    fn load_primitive(_array: &dyn ArrayClassInstance, _offset: usize, _count: usize) -> Result<Option<Vec<Self>>> {
        Ok(None)
    }

    /// Write the range for a matching primitive component. Return false without writing for the JVM to store tagged values.
    fn store_primitive(_array: &mut dyn ArrayClassInstance, _offset: usize, _values: &[Self]) -> Result<bool> {
        Ok(false)
    }
}

// Casting numeric slices to raw array bytes assumes a little-endian host.
macro_rules! primitive_elements {
    ($($ty:ty => $kind:ident),+ $(,)?) => {
        $(impl ArrayElement for $ty {
            type Stored = Self;

            fn load_primitive(array: &dyn ArrayClassInstance, offset: usize, count: usize) -> Result<Option<Vec<Self>>> {
                if array.element_type() != JavaType::$kind {
                    return Ok(None);
                }
                let mut values = vec![<$ty>::default(); count];
                array.read(offset, bytemuck::cast_slice_mut(&mut values))?;
                Ok(Some(values))
            }

            fn store_primitive(array: &mut dyn ArrayClassInstance, offset: usize, values: &[Self]) -> Result<bool> {
                if array.element_type() != JavaType::$kind {
                    return Ok(false);
                }
                array.write(offset, bytemuck::cast_slice(values))?;
                Ok(true)
            }
        })+
    };
}

primitive_elements!(i8 => Byte, u16 => Char, i16 => Short, i32 => Int, i64 => Long, f32 => Float, f64 => Double);

impl ArrayElement for bool {
    type Stored = Self;

    fn load_primitive(array: &dyn ArrayClassInstance, offset: usize, count: usize) -> Result<Option<Vec<Self>>> {
        if array.element_type() != JavaType::Boolean {
            return Ok(None);
        }
        let mut bytes = vec![0; count];
        array.read(offset, &mut bytes)?;
        Ok(Some(bytes.into_iter().map(|b| b != 0).collect()))
    }

    fn store_primitive(array: &mut dyn ArrayClassInstance, offset: usize, values: &[Self]) -> Result<bool> {
        if array.element_type() != JavaType::Boolean {
            return Ok(false);
        }
        array.write(offset, bytemuck::cast_slice(values))?;
        Ok(true)
    }
}

impl ArrayElement for JavaValue {
    type Stored = JavaValue;
}

impl ArrayElement for Box<dyn ClassInstance> {
    type Stored = JavaValue;
}

impl ArrayElement for Option<Box<dyn ClassInstance>> {
    type Stored = JavaValue;
}

impl<T> ArrayElement for ClassInstanceRef<T> {
    type Stored = JavaValue;
}

pub trait ArrayClassInstance: ClassInstance + ArrayRawBufferMut {
    /// The component type declared by the array class.
    fn element_type(&self) -> JavaType;
    fn store(&mut self, offset: usize, values: Box<[JavaValue]>) -> Result<()>;
    fn load(&self, offset: usize, count: usize) -> Result<Vec<JavaValue>>;
    fn length(&self) -> usize;
}

/// Raw primitive array storage. Offsets count Java elements and buffer lengths count bytes.
/// Multibyte elements are little-endian, floating-point values retain their IEEE bits,
/// and a nonzero boolean byte is true. Each call transfers the supplied byte range as one operation.
pub trait ArrayRawBuffer: Send {
    fn read(&self, offset: usize, buffer: &mut [u8]) -> Result<()>;
}

pub trait ArrayRawBufferMut: ArrayRawBuffer {
    fn write(&mut self, offset: usize, buffer: &[u8]) -> Result<()>;
}

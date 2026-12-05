use alloc::{vec, vec::Vec};
use core::mem;

use jvm::JavaValue;

pub struct StackFrame {
    pub local_variables: Vec<JavaValue>,
    // `operand_stack[..stack_top]` is the stack. Slots above it are kept so that a push writes into an existing slot and a primitive
    // push replaces only the payload of a slot of the same type. A pop moves a reference out and leaves Void, so these slots never hold one.
    operand_stack: Vec<JavaValue>,
    stack_top: usize,
}

impl StackFrame {
    pub fn new(max_locals: usize, max_stack: usize) -> Self {
        Self {
            local_variables: vec![JavaValue::Void; max_locals],
            operand_stack: Vec::with_capacity(max_stack),
            stack_top: 0,
        }
    }

    // Forced because LLVM otherwise keeps this and the typed helpers below as calls in the dispatch loop, which cost more than their bodies.
    #[inline(always)]
    pub fn push(&mut self, value: JavaValue) {
        match self.operand_stack.get_mut(self.stack_top) {
            Some(slot) => *slot = value,
            None => self.operand_stack.push(value),
        }
        self.stack_top += 1;
    }

    pub fn pop(&mut self) -> JavaValue {
        self.stack_top -= 1;
        mem::replace(&mut self.operand_stack[self.stack_top], JavaValue::Void)
    }

    #[inline(always)]
    pub fn push_primitive<T: Primitive>(&mut self, value: T) {
        if self.stack_top == self.operand_stack.len() {
            self.operand_stack.push(JavaValue::Void);
        }
        value.write(&mut self.operand_stack[self.stack_top]);
        self.stack_top += 1;
    }

    pub fn pop_primitive<T: Primitive>(&mut self) -> T {
        self.stack_top -= 1;
        T::read(&self.operand_stack[self.stack_top])
    }

    #[inline(always)]
    pub fn load<T: Primitive>(&mut self, index: usize) {
        let value = T::read(&self.local_variables[index]);
        self.push_primitive(value);
    }

    #[inline(always)]
    pub fn store<T: Primitive>(&mut self, index: usize) {
        let value: T = self.pop_primitive();
        value.write(&mut self.local_variables[index]);
    }

    pub fn peek(&self) -> &JavaValue {
        &self.operand_stack[self.stack_top - 1]
    }

    pub fn clear(&mut self) {
        self.operand_stack.clear();
        self.stack_top = 0;
    }

    // Moves the top `count` values out in stack order.
    pub fn pop_values(&mut self, count: usize) -> Vec<JavaValue> {
        let start = self.stack_top - count;
        let values = self.operand_stack[start..self.stack_top]
            .iter_mut()
            .map(|slot| mem::replace(slot, JavaValue::Void))
            .collect();
        self.stack_top = start;
        values
    }
}

// The payload of an int, long, float or double value, read and written without moving the whole `JavaValue`.
pub trait Primitive {
    fn read(value: &JavaValue) -> Self;
    fn write(self, value: &mut JavaValue);
}

impl Primitive for i32 {
    fn read(value: &JavaValue) -> Self {
        match value {
            JavaValue::Int(x) => *x,
            _ => panic!("Expected int, got {:?}", value),
        }
    }

    fn write(self, value: &mut JavaValue) {
        match value {
            JavaValue::Int(x) => *x = self,
            _ => *value = JavaValue::Int(self),
        }
    }
}

impl Primitive for i64 {
    fn read(value: &JavaValue) -> Self {
        match value {
            JavaValue::Long(x) => *x,
            _ => panic!("Expected long, got {:?}", value),
        }
    }

    fn write(self, value: &mut JavaValue) {
        match value {
            JavaValue::Long(x) => *x = self,
            _ => *value = JavaValue::Long(self),
        }
    }
}

impl Primitive for f32 {
    fn read(value: &JavaValue) -> Self {
        match value {
            JavaValue::Float(x) => *x,
            _ => panic!("Expected float, got {:?}", value),
        }
    }

    fn write(self, value: &mut JavaValue) {
        match value {
            JavaValue::Float(x) => *x = self,
            _ => *value = JavaValue::Float(self),
        }
    }
}

impl Primitive for f64 {
    fn read(value: &JavaValue) -> Self {
        match value {
            JavaValue::Double(x) => *x,
            _ => panic!("Expected double, got {:?}", value),
        }
    }

    fn write(self, value: &mut JavaValue) {
        match value {
            JavaValue::Double(x) => *x = self,
            _ => *value = JavaValue::Double(self),
        }
    }
}

use alloc::{boxed::Box, format, string::String, vec::Vec};
use core::{future::poll_fn, mem, task::Poll};

use classfile::{AttributeInfoCode, ConstantPoolReference, Opcode};
use jvm::{ClassInstance, JavaChar, JavaError, JavaValue, Jvm, ResolvedInstanceField, Result};
use jvm_types::JavaType;

use crate::{resolved_references::ResolvedReferences, stack_frame::StackFrame};

const INSTRUCTIONS_PER_YIELD: u32 = 10_000;

// Where the synchronous part of dispatch stops; `execute` completes each case.
enum Exit<'a> {
    Return(JavaValue),
    Yield,
    // Exception class and message to instantiate and throw
    Throw(&'static str, String),
    // An instruction that awaits, already counted and stepped past
    Suspend(&'a Opcode),
}

pub struct Interpreter;

impl Interpreter {
    pub async fn run(
        jvm: &Jvm,
        code_attribute: &AttributeInfoCode,
        resolved_references: &ResolvedReferences,
        args: Box<[JavaValue]>,
        return_type: &JavaType,
    ) -> Result<JavaValue> {
        let mut stack_frame = StackFrame::new(code_attribute.max_locals as usize, code_attribute.max_stack as usize);
        let mut local_index = 0;
        for value in args {
            let value = Self::to_stack_frame_type(value);
            // long and double take two slots in local variables.
            let slots = if matches!(value, JavaValue::Long(_) | JavaValue::Double(_)) {
                2
            } else {
                1
            };
            stack_frame.local_variables[local_index] = value;
            local_index += slots;
        }

        let mut next_index = 0;
        let mut instructions_remaining = INSTRUCTIONS_PER_YIELD;
        loop {
            let result = Self::execute(
                jvm,
                code_attribute,
                resolved_references,
                &mut next_index,
                &mut stack_frame,
                return_type,
                &mut instructions_remaining,
            )
            .await;
            match result {
                Ok(value) => return Ok(value),
                Err(JavaError::JavaException(e)) => {
                    // throwing opcodes never branch, so the failed instruction is the one before next_index
                    let pc = code_attribute.code[next_index - 1].0;
                    let exception_handler = Self::find_exception_handler(jvm, &*e, code_attribute, pc).await;
                    if let Some(x) = exception_handler {
                        stack_frame.clear();
                        stack_frame.push(JavaValue::Object(Some(e)));

                        next_index = code_attribute.pc_to_index[x as usize] as usize;
                    } else {
                        return Err(JavaError::JavaException(e));
                    }
                }
            }
        }
    }

    async fn execute(
        jvm: &Jvm,
        code_attribute: &AttributeInfoCode,
        resolved_references: &ResolvedReferences,
        next_index: &mut usize,
        stack_frame: &mut StackFrame,
        return_type: &JavaType,
        instructions_remaining: &mut u32,
    ) -> Result<JavaValue> {
        // Keep dispatch in one future; only restart it when a Java exception is caught.
        loop {
            let opcode = match Self::execute_sync(
                jvm,
                code_attribute,
                resolved_references,
                next_index,
                stack_frame,
                return_type,
                instructions_remaining,
            )? {
                Exit::Return(value) => return Ok(value),
                Exit::Yield => {
                    Self::yield_now().await;
                    *instructions_remaining = INSTRUCTIONS_PER_YIELD;
                    continue;
                }
                Exit::Throw(class_name, message) => return Err(jvm.exception(class_name, &message).await),
                Exit::Suspend(opcode) => opcode,
            };
            match opcode {
                Opcode::Aaload => {
                    // TODO type checking
                    let index: i32 = stack_frame.pop_primitive();
                    let array: Option<Box<dyn ClassInstance>> = stack_frame.pop().into();
                    let Some(array) = array else {
                        return Err(jvm.exception("java/lang/NullPointerException", "Array is null").await);
                    };
                    if index < 0 {
                        return Err(jvm.exception("java/lang/ArrayIndexOutOfBoundsException", &format!("{}", index)).await);
                    }

                    let value = jvm.load_array(&array, index as usize, 1).await?.pop().unwrap();

                    stack_frame.push(Self::to_stack_frame_type(value));
                }
                Opcode::Aastore => {
                    // TODO type checking
                    let value = stack_frame.pop();
                    let index: i32 = stack_frame.pop_primitive();
                    let array: Option<Box<dyn ClassInstance>> = stack_frame.pop().into();
                    let Some(mut array) = array else {
                        return Err(jvm.exception("java/lang/NullPointerException", "Array is null").await);
                    };

                    let Some(length) = array.as_array_instance().map(|x| x.length()) else {
                        return Err(jvm.exception("java/lang/IllegalArgumentException", "Not an array").await);
                    };

                    // JVMS: aastore reports an out-of-bounds index before any ArrayStoreException type check
                    if index as usize >= length {
                        return Err(jvm.exception("java/lang/ArrayIndexOutOfBoundsException", &format!("{}", index)).await);
                    }

                    let stored: &Option<Box<dyn ClassInstance>> = (&value).into();
                    if let Some(stored) = stored
                        && !jvm.array_store_allowed(&*array, &**stored)
                    {
                        return Err(jvm.exception("java/lang/ArrayStoreException", &stored.class_definition().name()).await);
                    }

                    jvm.store_array(&mut array, index as usize, [value]).await?;
                }
                Opcode::Anewarray(x) => {
                    let length: i32 = stack_frame.pop_primitive();
                    if length < 0 {
                        return Err(jvm.exception("java/lang/NegativeArraySizeException", &format!("{}", length)).await);
                    }
                    let class_name = x.as_class();
                    let element_type_name = if class_name.starts_with('[') {
                        alloc::string::String::from(class_name)
                    } else {
                        format!("L{};", class_name)
                    };
                    let array = jvm.instantiate_array(&element_type_name, length as _).await?;

                    stack_frame.push(JavaValue::Object(Some(array)));
                }
                Opcode::Arraylength => {
                    let array: Option<Box<dyn ClassInstance>> = stack_frame.pop().into();
                    if array.is_none() {
                        return Err(jvm.exception("java/lang/NullPointerException", "Array is null").await);
                    }

                    let length = jvm.array_length(&array.unwrap()).await?;
                    stack_frame.push_primitive::<i32>(length as _);
                }
                Opcode::Getfield(x) | Opcode::Putfield(x) => {
                    let x = x.as_field_ref();
                    let field = resolved_references
                        .resolve_field(*next_index - 1, jvm.resolve_field_ref(&x.class, &x.name, &x.descriptor))
                        .await?;
                    if let Some(Exit::Throw(class_name, message)) = Self::access_field(jvm, opcode, field, stack_frame)? {
                        return Err(jvm.exception(class_name, &message).await);
                    }
                }
                Opcode::Getstatic(x) => {
                    let x = x.as_field_ref();
                    let field = match resolved_references.static_field(*next_index - 1) {
                        Some(field) => field,
                        None => {
                            resolved_references
                                .resolve_static_field(*next_index - 1, jvm.resolve_static_field_ref(&x.class, &x.name, &x.descriptor))
                                .await?
                        }
                    };
                    let value = jvm.get_resolved_static_field(&field).await?;

                    stack_frame.push(Self::to_stack_frame_type(value));
                }
                Opcode::Invokeinterface(x, _count, _zero) => {
                    let x = x.as_interface_method_ref();
                    let params = Self::extract_invoke_args(stack_frame, &x.r#type, false);

                    let instance: Option<Box<dyn ClassInstance>> = stack_frame.pop().into();
                    if instance.is_none() {
                        return Err(jvm
                            .exception(
                                "java/lang/NullPointerException",
                                &format!("Method {}::{}:{} is called on null", x.class, x.name, x.descriptor),
                            )
                            .await);
                    }

                    let instance = instance.unwrap();
                    let result = jvm
                        .invoke_virtual(&instance, &instance.class_definition().name(), &x.name, &x.descriptor, params)
                        .await?;
                    Self::push_invoke_result(stack_frame, result);
                }
                Opcode::Invokespecial(x) => {
                    let x = x.as_method_ref();
                    let args = Self::extract_invoke_args(stack_frame, &x.r#type, true).into_boxed_slice();

                    let instance: &Option<Box<dyn ClassInstance>> = (&args[0]).into();
                    if instance.is_none() {
                        return Err(jvm
                            .exception(
                                "java/lang/NullPointerException",
                                &format!("Method {}::{}:{} is called on null", x.class, x.name, x.descriptor),
                            )
                            .await);
                    }

                    let method = match resolved_references.method(*next_index - 1) {
                        Some(method) => method,
                        None => {
                            resolved_references
                                .resolve_method(*next_index - 1, jvm.resolve_special_method(&x.class, &x.name, &x.descriptor))
                                .await?
                        }
                    };
                    let result = jvm.invoke_resolved(&method, args).await?;
                    Self::push_invoke_result(stack_frame, result);
                }
                Opcode::Invokestatic(x) => {
                    let x = x.as_method_ref();
                    let params = Self::extract_invoke_args(stack_frame, &x.r#type, false);

                    let method = match resolved_references.method(*next_index - 1) {
                        Some(method) => method,
                        None => {
                            resolved_references
                                .resolve_method(*next_index - 1, jvm.resolve_static_method(&x.class, &x.name, &x.descriptor))
                                .await?
                        }
                    };
                    let result = jvm.invoke_resolved(&method, params.into_boxed_slice()).await?;
                    Self::push_invoke_result(stack_frame, result);
                }
                Opcode::Invokevirtual(x) => {
                    let x = x.as_method_ref();
                    let args = Self::extract_invoke_args(stack_frame, &x.r#type, true).into_boxed_slice();

                    let instance: &Option<Box<dyn ClassInstance>> = (&args[0]).into();
                    let Some(instance) = instance.as_deref() else {
                        return Err(jvm
                            .exception(
                                "java/lang/NullPointerException",
                                &format!("Method {}::{}:{} is called on null", x.class, x.name, x.descriptor),
                            )
                            .await);
                    };

                    let method = match resolved_references.virtual_method(*next_index - 1) {
                        Some(method) => method,
                        None => {
                            resolved_references
                                .resolve_virtual_method(*next_index - 1, jvm.resolve_virtual_method(&x.class, &x.name, &x.descriptor))
                                .await?
                        }
                    };
                    let selected = jvm.select_virtual_method(instance, &method).await?;
                    let result = jvm.invoke_resolved(&selected, args).await?;
                    Self::push_invoke_result(stack_frame, result);
                }
                Opcode::Ldc(x) | Opcode::LdcW(x) | Opcode::Ldc2W(x) => {
                    let value = match x {
                        ConstantPoolReference::Integer(x) => JavaValue::Int(*x),
                        ConstantPoolReference::Float(x) => JavaValue::Float(*x),
                        ConstantPoolReference::Long(x) => JavaValue::Long(*x),
                        ConstantPoolReference::Double(x) => JavaValue::Double(*x),
                        ConstantPoolReference::String(x) => JavaValue::Object(Some(jvm.intern_string(x).await?)),
                        ConstantPoolReference::Class(x) => JavaValue::Object(Some(jvm.resolve_class(x).await?.java_class())),
                        _ => unimplemented!(),
                    };
                    stack_frame.push(value);
                }
                Opcode::Monitorenter => {
                    let object: Option<Box<dyn ClassInstance>> = stack_frame.pop().into();
                    let Some(object) = object else {
                        return Err(jvm.exception("java/lang/NullPointerException", "monitorenter on null").await);
                    };
                    jvm.monitor_enter(&object).await?;
                }
                Opcode::Monitorexit => {
                    let object: Option<Box<dyn ClassInstance>> = stack_frame.pop().into();
                    let Some(object) = object else {
                        return Err(jvm.exception("java/lang/NullPointerException", "monitorexit on null").await);
                    };
                    jvm.monitor_exit(&object).await?;
                }
                Opcode::Multianewarray(x, d) => {
                    let mut dimensions: Vec<i32> = (0..*d).map(|_| stack_frame.pop().into()).collect();
                    dimensions.reverse();
                    for dim in &dimensions {
                        if *dim < 0 {
                            return Err(jvm.exception("java/lang/NegativeArraySizeException", &format!("{}", dim)).await);
                        }
                    }

                    let array = Self::new_multi_array(jvm, x.as_class(), &dimensions).await?;

                    stack_frame.push(JavaValue::Object(Some(array)));
                }
                Opcode::New(x) => {
                    let class = jvm.instantiate_class(x.as_class()).await?;

                    stack_frame.push(JavaValue::Object(Some(class)));
                }
                Opcode::Newarray(x) => {
                    let element_type_name = match x {
                        4 => "Z",
                        5 => "C",
                        6 => "F",
                        7 => "D",
                        8 => "B",
                        9 => "S",
                        10 => "I",
                        11 => "J",
                        _ => panic!("Invalid array type {}", x),
                    };

                    let length: i32 = stack_frame.pop_primitive();
                    if length < 0 {
                        return Err(jvm.exception("java/lang/NegativeArraySizeException", &format!("{}", length)).await);
                    }
                    let array = jvm.instantiate_array(element_type_name, length as _).await?;

                    stack_frame.push(JavaValue::Object(Some(array)));
                }
                Opcode::Putstatic(x) => {
                    let x = x.as_field_ref();
                    let value = Self::to_field_type(&x.r#type, stack_frame.pop());

                    let field = match resolved_references.static_field(*next_index - 1) {
                        Some(field) => field,
                        None => {
                            resolved_references
                                .resolve_static_field(*next_index - 1, jvm.resolve_static_field_ref(&x.class, &x.name, &x.descriptor))
                                .await?
                        }
                    };
                    jvm.put_resolved_static_field(&field, value).await?
                }
                _ => unreachable!(),
            }
        }
    }

    // Runs instructions that never await as a plain function, so its state is not kept in the future, until one has to await, the
    // method returns, or the yield budget runs out.
    fn execute_sync<'a>(
        jvm: &Jvm,
        code_attribute: &'a AttributeInfoCode,
        resolved_references: &ResolvedReferences,
        next_index: &mut usize,
        stack_frame: &mut StackFrame,
        return_type: &JavaType,
        instructions_remaining: &mut u32,
    ) -> Result<Exit<'a>> {
        // Copied into locals so that the dispatch loop can keep them in registers.
        let mut index = *next_index;
        let mut remaining = *instructions_remaining;
        let result = Self::dispatch(
            jvm,
            code_attribute,
            resolved_references,
            &mut index,
            stack_frame,
            return_type,
            &mut remaining,
        );
        *next_index = index;
        *instructions_remaining = remaining;
        result
    }

    #[inline(always)]
    fn dispatch<'a>(
        jvm: &Jvm,
        code_attribute: &'a AttributeInfoCode,
        resolved_references: &ResolvedReferences,
        next_index: &mut usize,
        stack_frame: &mut StackFrame,
        return_type: &JavaType,
        instructions_remaining: &mut u32,
    ) -> Result<Exit<'a>> {
        while let Some((_, opcode)) = code_attribute.code.get(*next_index) {
            if *instructions_remaining == 0 {
                return Ok(Exit::Yield);
            }
            *instructions_remaining -= 1;
            *next_index += 1;
            tracing::trace!("Opcode {opcode:?}");
            match opcode {
                Opcode::AconstNull => stack_frame.push(JavaValue::Object(None)),
                Opcode::Aload(x) => {
                    let value = stack_frame.local_variables[*x as usize].clone();
                    stack_frame.push(value);
                }
                Opcode::Dload(x) => stack_frame.load::<f64>(*x as usize),
                Opcode::Fload(x) => stack_frame.load::<f32>(*x as usize),
                Opcode::Iload(x) => stack_frame.load::<i32>(*x as usize),
                Opcode::Lload(x) => stack_frame.load::<i64>(*x as usize),
                Opcode::Athrow => {
                    let exception: Option<Box<dyn ClassInstance>> = stack_frame.pop().into();

                    if exception.is_none() {
                        return Ok(Exit::Throw("java/lang/NullPointerException", "null".into()));
                    }

                    return Err(JavaError::JavaException(exception.unwrap()));
                }
                Opcode::Areturn | Opcode::Dreturn | Opcode::Freturn | Opcode::Ireturn | Opcode::Lreturn => {
                    let return_value = stack_frame.pop();
                    if matches!(opcode, Opcode::Ireturn) {
                        let value: i32 = return_value.into();
                        return Ok(Exit::Return(match return_type {
                            JavaType::Boolean => JavaValue::Boolean(value & 1 != 0),
                            JavaType::Char => JavaValue::Char(value as _),
                            JavaType::Byte => JavaValue::Byte(value as _),
                            JavaType::Short => JavaValue::Short(value as _),
                            _ => JavaValue::Int(value),
                        }));
                    }
                    return Ok(Exit::Return(return_value));
                }
                Opcode::Astore(x) => {
                    let value = stack_frame.pop();
                    stack_frame.local_variables[*x as usize] = value;
                }
                Opcode::Dstore(x) => stack_frame.store::<f64>(*x as usize),
                Opcode::Fstore(x) => stack_frame.store::<f32>(*x as usize),
                Opcode::Istore(x) => stack_frame.store::<i32>(*x as usize),
                Opcode::Lstore(x) => stack_frame.store::<i64>(*x as usize),
                Opcode::Bipush(x) => stack_frame.push_primitive::<i32>(*x as i32),
                Opcode::Checkcast(x) => {
                    let top_stack: &Option<Box<dyn ClassInstance>> = stack_frame.peek().into();

                    if !top_stack.is_none() && !jvm.is_instance(&**top_stack.as_ref().unwrap(), x.as_class()) {
                        return Ok(Exit::Throw("java/lang/ClassCastException", "Invalid cast".into()));
                    }
                }
                Opcode::D2f => {
                    let value: f64 = stack_frame.pop_primitive();
                    stack_frame.push_primitive::<f32>(value as _);
                }
                Opcode::D2i => {
                    let value: f64 = stack_frame.pop_primitive();
                    stack_frame.push_primitive::<i32>(value as _);
                }
                Opcode::D2l => {
                    let value: f64 = stack_frame.pop_primitive();
                    stack_frame.push_primitive::<i64>(value as _);
                }
                Opcode::Dadd => {
                    let value2: f64 = stack_frame.pop_primitive();
                    let value1: f64 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<f64>(value1 + value2);
                }
                Opcode::Dcmpg => {
                    let value2: f64 = stack_frame.pop_primitive();
                    let value1: f64 = stack_frame.pop_primitive();

                    if value1.is_nan() || value2.is_nan() {
                        stack_frame.push_primitive::<i32>(1);
                    } else {
                        stack_frame.push_primitive::<i32>(value1.partial_cmp(&value2).unwrap() as _);
                    }
                }
                Opcode::Dcmpl => {
                    let value2: f64 = stack_frame.pop_primitive();
                    let value1: f64 = stack_frame.pop_primitive();

                    if value1.is_nan() || value2.is_nan() {
                        stack_frame.push_primitive::<i32>(-1);
                    } else {
                        stack_frame.push_primitive::<i32>(value1.partial_cmp(&value2).unwrap() as _);
                    }
                }
                Opcode::Dconst(x) => {
                    stack_frame.push_primitive::<f64>(*x as f64);
                }
                Opcode::Ddiv => {
                    let value2: f64 = stack_frame.pop_primitive();
                    let value1: f64 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<f64>(value1 / value2);
                }
                Opcode::Dmul => {
                    let value2: f64 = stack_frame.pop_primitive();
                    let value1: f64 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<f64>(value1 * value2);
                }
                Opcode::Dneg => {
                    let value: f64 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<f64>(-value);
                }
                Opcode::Dup => {
                    let value = stack_frame.pop();
                    stack_frame.push(value.clone());
                    stack_frame.push(value);
                }
                Opcode::Dup2 => {
                    let value = stack_frame.pop();
                    if matches!(value, JavaValue::Long(_) | JavaValue::Double(_)) {
                        stack_frame.push(value.clone());
                        stack_frame.push(value);
                    } else {
                        let value2 = stack_frame.pop();
                        stack_frame.push(value2.clone());
                        stack_frame.push(value.clone());
                        stack_frame.push(value2);
                        stack_frame.push(value);
                    }
                }
                Opcode::Dup2X1 => {
                    let value1 = stack_frame.pop();
                    let value2 = stack_frame.pop();

                    if matches!(value1, JavaValue::Long(_) | JavaValue::Double(_)) {
                        stack_frame.push(value1.clone());
                        stack_frame.push(value2);
                        stack_frame.push(value1);
                    } else {
                        let value3 = stack_frame.pop();
                        stack_frame.push(value2.clone());
                        stack_frame.push(value1.clone());
                        stack_frame.push(value3);
                        stack_frame.push(value2);
                        stack_frame.push(value1);
                    }
                }
                Opcode::Dup2X2 => {
                    let value1 = stack_frame.pop();
                    let value2 = stack_frame.pop();

                    if matches!(value1, JavaValue::Long(_) | JavaValue::Double(_)) && matches!(value2, JavaValue::Long(_) | JavaValue::Double(_)) {
                        // form4
                        stack_frame.push(value1.clone());
                        stack_frame.push(value2);
                        stack_frame.push(value1);
                    } else if matches!(value1, JavaValue::Long(_) | JavaValue::Double(_)) {
                        // form2
                        let value3 = stack_frame.pop();

                        stack_frame.push(value1.clone());
                        stack_frame.push(value3);
                        stack_frame.push(value2);
                        stack_frame.push(value1);
                    } else {
                        let value3 = stack_frame.pop();

                        if matches!(value3, JavaValue::Long(_) | JavaValue::Double(_)) {
                            // form3
                            stack_frame.push(value2.clone());
                            stack_frame.push(value1.clone());
                            stack_frame.push(value3);
                            stack_frame.push(value2);
                            stack_frame.push(value1);
                        } else {
                            // form1
                            let value4 = stack_frame.pop();

                            stack_frame.push(value2.clone());
                            stack_frame.push(value1.clone());
                            stack_frame.push(value4);
                            stack_frame.push(value3);
                            stack_frame.push(value2);
                            stack_frame.push(value1);
                        }
                    }
                }
                Opcode::DupX1 => {
                    let value1 = stack_frame.pop();
                    let value2 = stack_frame.pop();

                    stack_frame.push(value1.clone());
                    stack_frame.push(value2.clone());
                    stack_frame.push(value1);
                }
                Opcode::DupX2 => {
                    let value1 = stack_frame.pop();
                    let value2 = stack_frame.pop();
                    if matches!(value2, JavaValue::Long(_) | JavaValue::Double(_)) {
                        stack_frame.push(value1.clone());
                        stack_frame.push(value2.clone());
                        stack_frame.push(value1);
                    } else {
                        let value3 = stack_frame.pop();
                        stack_frame.push(value1.clone());
                        stack_frame.push(value3.clone());
                        stack_frame.push(value2.clone());
                        stack_frame.push(value1);
                    }
                }
                Opcode::Drem => {
                    let value2: f64 = stack_frame.pop_primitive();
                    let value1: f64 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<f64>(value1 % value2);
                }
                Opcode::Dsub => {
                    let value2: f64 = stack_frame.pop_primitive();
                    let value1: f64 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<f64>(value1 - value2);
                }
                Opcode::F2d => {
                    let value: f32 = stack_frame.pop_primitive();
                    stack_frame.push_primitive::<f64>(value as _);
                }
                Opcode::F2i => {
                    let value: f32 = stack_frame.pop_primitive();
                    stack_frame.push_primitive::<i32>(value as _);
                }
                Opcode::F2l => {
                    let value: f32 = stack_frame.pop_primitive();
                    stack_frame.push_primitive::<i64>(value as _);
                }
                Opcode::Fadd => {
                    let value2: f32 = stack_frame.pop_primitive();
                    let value1: f32 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<f32>(value1 + value2);
                }
                Opcode::Fcmpg => {
                    let value2: f32 = stack_frame.pop_primitive();
                    let value1: f32 = stack_frame.pop_primitive();

                    if value1.is_nan() || value2.is_nan() {
                        stack_frame.push_primitive::<i32>(1);
                    } else {
                        stack_frame.push_primitive::<i32>(value1.partial_cmp(&value2).unwrap() as _);
                    }
                }
                Opcode::Fcmpl => {
                    let value2: f32 = stack_frame.pop_primitive();
                    let value1: f32 = stack_frame.pop_primitive();

                    if value1.is_nan() || value2.is_nan() {
                        stack_frame.push_primitive::<i32>(-1);
                    } else {
                        stack_frame.push_primitive::<i32>(value1.partial_cmp(&value2).unwrap() as _);
                    }
                }
                Opcode::Fconst(x) => {
                    stack_frame.push_primitive::<f32>(*x as f32);
                }
                Opcode::Fdiv => {
                    let value2: f32 = stack_frame.pop_primitive();
                    let value1: f32 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<f32>(value1 / value2);
                }
                Opcode::Fmul => {
                    let value2: f32 = stack_frame.pop_primitive();
                    let value1: f32 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<f32>(value1 * value2);
                }
                Opcode::Fneg => {
                    let value: f32 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<f32>(-value);
                }
                Opcode::Frem => {
                    let value2: f32 = stack_frame.pop_primitive();
                    let value1: f32 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<f32>(value1 % value2);
                }
                Opcode::Fsub => {
                    let value2: f32 = stack_frame.pop_primitive();
                    let value1: f32 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<f32>(value1 - value2);
                }
                Opcode::Goto(x) | Opcode::GotoW(x) => {
                    *next_index = *x as usize;
                }
                Opcode::I2b => {
                    let value: i32 = stack_frame.pop_primitive();
                    stack_frame.push_primitive::<i32>((value as i8) as i32);
                }
                Opcode::I2c => {
                    let value: i32 = stack_frame.pop_primitive();
                    stack_frame.push_primitive::<i32>(value as JavaChar as _);
                }
                Opcode::I2d => {
                    let value: i32 = stack_frame.pop_primitive();
                    stack_frame.push_primitive::<f64>(value as _);
                }
                Opcode::I2f => {
                    let value: i32 = stack_frame.pop_primitive();
                    stack_frame.push_primitive::<f32>(value as _);
                }
                Opcode::I2l => {
                    let value: i32 = stack_frame.pop_primitive();
                    stack_frame.push_primitive::<i64>(value as _);
                }
                Opcode::I2s => {
                    let value: i32 = stack_frame.pop_primitive();
                    stack_frame.push_primitive::<i32>((value as i16) as i32);
                }
                Opcode::Iadd => {
                    let value2: i32 = stack_frame.pop_primitive();
                    let value1: i32 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i32>(value1.wrapping_add(value2));
                }
                Opcode::Iand => {
                    let value2: i32 = stack_frame.pop_primitive();
                    let value1: i32 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i32>(value1 & value2);
                }
                Opcode::Iconst(x) => stack_frame.push_primitive::<i32>(*x as i32),
                Opcode::Idiv => {
                    let value2: i32 = stack_frame.pop_primitive();
                    let value1: i32 = stack_frame.pop_primitive();

                    if value2 == 0 {
                        return Ok(Exit::Throw("java/lang/ArithmeticException", "Division by zero".into()));
                    }

                    stack_frame.push_primitive::<i32>(value1.wrapping_div(value2));
                }
                Opcode::IfAcmpeq(x) => {
                    let value2: Option<Box<dyn ClassInstance>> = stack_frame.pop().into();
                    let value1: Option<Box<dyn ClassInstance>> = stack_frame.pop().into();

                    if value1 == value2 {
                        *next_index = *x as usize;
                    }
                }
                Opcode::IfAcmpne(x) => {
                    let value2: Option<Box<dyn ClassInstance>> = stack_frame.pop().into();
                    let value1: Option<Box<dyn ClassInstance>> = stack_frame.pop().into();

                    if value1 != value2 {
                        *next_index = *x as usize;
                    }
                }
                Opcode::IfIcmpeq(x) => {
                    if Self::integer_condition(stack_frame, |x, y| x == y) {
                        *next_index = *x as usize;
                    }
                }
                Opcode::IfIcmpge(x) => {
                    if Self::integer_condition(stack_frame, |x, y| x >= y) {
                        *next_index = *x as usize;
                    }
                }
                Opcode::IfIcmpgt(x) => {
                    if Self::integer_condition(stack_frame, |x, y| x > y) {
                        *next_index = *x as usize;
                    }
                }
                Opcode::IfIcmple(x) => {
                    if Self::integer_condition(stack_frame, |x, y| x <= y) {
                        *next_index = *x as usize;
                    }
                }
                Opcode::IfIcmplt(x) => {
                    if Self::integer_condition(stack_frame, |x, y| x < y) {
                        *next_index = *x as usize;
                    }
                }
                Opcode::IfIcmpne(x) => {
                    if Self::integer_condition(stack_frame, |x, y| x != y) {
                        *next_index = *x as usize;
                    }
                }
                Opcode::Ifeq(x) => {
                    if Self::integer_condition_single(stack_frame, |x| x == 0) {
                        *next_index = *x as usize;
                    }
                }
                Opcode::Ifge(x) => {
                    if Self::integer_condition_single(stack_frame, |x| x >= 0) {
                        *next_index = *x as usize;
                    }
                }
                Opcode::Ifgt(x) => {
                    if Self::integer_condition_single(stack_frame, |x| x > 0) {
                        *next_index = *x as usize;
                    }
                }
                Opcode::Ifle(x) => {
                    if Self::integer_condition_single(stack_frame, |x| x <= 0) {
                        *next_index = *x as usize;
                    }
                }
                Opcode::Iflt(x) => {
                    if Self::integer_condition_single(stack_frame, |x| x < 0) {
                        *next_index = *x as usize;
                    }
                }
                Opcode::Ifne(x) => {
                    if Self::integer_condition_single(stack_frame, |x| x != 0) {
                        *next_index = *x as usize;
                    }
                }
                Opcode::Ifnonnull(x) => {
                    let value: Option<Box<dyn ClassInstance>> = stack_frame.pop().into();

                    if value.is_some() {
                        *next_index = *x as usize;
                    }
                }
                Opcode::Ifnull(x) => {
                    let value: Option<Box<dyn ClassInstance>> = stack_frame.pop().into();

                    if value.is_none() {
                        *next_index = *x as usize;
                    }
                }
                Opcode::Iinc(x, y) => {
                    let JavaValue::Int(value) = &mut stack_frame.local_variables[*x as usize] else {
                        panic!("Expected int local")
                    };

                    *value = value.wrapping_add(*y as i32);
                }
                Opcode::Imul => {
                    let value2: i32 = stack_frame.pop_primitive();
                    let value1: i32 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i32>(value1.wrapping_mul(value2));
                }
                Opcode::Ineg => {
                    let value: i32 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i32>(value.wrapping_neg());
                }
                Opcode::Instanceof(x) => {
                    let instance: Option<Box<dyn ClassInstance>> = stack_frame.pop().into();

                    let result = if let Some(instance) = instance {
                        jvm.is_instance(&*instance, x.as_class())
                    } else {
                        false
                    };
                    stack_frame.push_primitive::<i32>(result as _);
                }
                Opcode::Invokedynamic(_) => {
                    todo!()
                }
                Opcode::Ior => {
                    let value2: i32 = stack_frame.pop_primitive();
                    let value1: i32 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i32>(value1 | value2);
                }
                Opcode::Irem => {
                    let value2: i32 = stack_frame.pop_primitive();
                    let value1: i32 = stack_frame.pop_primitive();

                    if value2 == 0 {
                        return Ok(Exit::Throw("java/lang/ArithmeticException", "Division by zero".into()));
                    }

                    stack_frame.push_primitive::<i32>(value1.wrapping_rem(value2));
                }
                Opcode::Ishl => {
                    let value2: i32 = stack_frame.pop_primitive();
                    let value1: i32 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i32>(value1 << (value2 & 0x1f));
                }
                Opcode::Ishr => {
                    let value2: i32 = stack_frame.pop_primitive();
                    let value1: i32 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i32>(value1 >> (value2 & 0x1f));
                }
                Opcode::Isub => {
                    let value2: i32 = stack_frame.pop_primitive();
                    let value1: i32 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i32>(value1.wrapping_sub(value2));
                }
                Opcode::Iushr => {
                    let value2: i32 = stack_frame.pop_primitive();
                    let value1: i32 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i32>(((value1 as u32) >> ((value2 as u32) & 0x1f)) as _);
                }
                Opcode::Ixor => {
                    let value2: i32 = stack_frame.pop_primitive();
                    let value1: i32 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i32>(value1 ^ value2);
                }
                Opcode::Jsr(x) | Opcode::JsrW(x) => {
                    // jsr and ret exchange instruction indices, not byte PCs.
                    stack_frame.push_primitive::<i32>(*next_index as i32);

                    *next_index = *x as usize;
                }
                Opcode::L2d => {
                    let value: i64 = stack_frame.pop_primitive();
                    stack_frame.push_primitive::<f64>(value as _);
                }
                Opcode::L2f => {
                    let value: i64 = stack_frame.pop_primitive();
                    stack_frame.push_primitive::<f32>(value as _);
                }
                Opcode::L2i => {
                    let value: i64 = stack_frame.pop_primitive();
                    stack_frame.push_primitive::<i32>(value as _);
                }
                Opcode::Ladd => {
                    let value2: i64 = stack_frame.pop_primitive();
                    let value1: i64 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i64>(value1.wrapping_add(value2));
                }
                Opcode::Land => {
                    let value2: i64 = stack_frame.pop_primitive();
                    let value1: i64 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i64>(value1 & value2);
                }
                Opcode::Lcmp => {
                    let value2: i64 = stack_frame.pop_primitive();
                    let value1: i64 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i32>(value1.cmp(&value2) as _);
                }
                Opcode::Lconst(x) => stack_frame.push_primitive::<i64>(*x as i64),
                Opcode::Ldiv => {
                    let value2: i64 = stack_frame.pop_primitive();
                    let value1: i64 = stack_frame.pop_primitive();

                    if value2 == 0 {
                        return Ok(Exit::Throw("java/lang/ArithmeticException", "Division by zero".into()));
                    }

                    stack_frame.push_primitive::<i64>(value1.wrapping_div(value2));
                }
                Opcode::Lmul => {
                    let value2: i64 = stack_frame.pop_primitive();
                    let value1: i64 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i64>(value1.wrapping_mul(value2));
                }
                Opcode::Lneg => {
                    let value: i64 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i64>(value.wrapping_neg());
                }
                Opcode::Lor => {
                    let value2: i64 = stack_frame.pop_primitive();
                    let value1: i64 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i64>(value1 | value2);
                }
                Opcode::Lrem => {
                    let value2: i64 = stack_frame.pop_primitive();
                    let value1: i64 = stack_frame.pop_primitive();

                    if value2 == 0 {
                        return Ok(Exit::Throw("java/lang/ArithmeticException", "Division by zero".into()));
                    }

                    stack_frame.push_primitive::<i64>(value1.wrapping_rem(value2));
                }
                Opcode::Lshl => {
                    let value2: i32 = stack_frame.pop_primitive();
                    let value1: i64 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i64>(value1 << (value2 & 0x3f));
                }
                Opcode::Lshr => {
                    let value2: i32 = stack_frame.pop_primitive();
                    let value1: i64 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i64>(value1 >> (value2 & 0x3f));
                }
                Opcode::Lsub => {
                    let value2: i64 = stack_frame.pop_primitive();
                    let value1: i64 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i64>(value1.wrapping_sub(value2));
                }
                Opcode::Lushr => {
                    let value2: i32 = stack_frame.pop_primitive();
                    let value1: i64 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i64>(((value1 as u64) >> ((value2 as u64) & 0x3f)) as _);
                }
                Opcode::Lxor => {
                    let value2: i64 = stack_frame.pop_primitive();
                    let value1: i64 = stack_frame.pop_primitive();

                    stack_frame.push_primitive::<i64>(value1 ^ value2);
                }
                Opcode::Lookupswitch(default, pairs) => {
                    let key: i32 = stack_frame.pop_primitive();

                    *next_index = pairs.iter().find(|(k, _)| *k == key).map_or(*default, |(_, target)| *target) as usize;
                }
                Opcode::Tableswitch(default, pairs) => {
                    let key: i32 = stack_frame.pop_primitive();

                    // tableswitch keys are consecutive from the first one; keys below it wrap past the end
                    let index = key.wrapping_sub(pairs[0].0) as u32 as usize;
                    *next_index = pairs.get(index).map_or(*default, |(_, target)| *target) as usize;
                }
                Opcode::Nop => {}
                Opcode::Pop => {
                    stack_frame.pop();
                }
                Opcode::Pop2 => {
                    let value = stack_frame.pop();
                    if !matches!(value, JavaValue::Long(_) | JavaValue::Double(_)) {
                        stack_frame.pop();
                    }
                }
                Opcode::Ret(x) => {
                    let value = stack_frame.local_variables[*x as usize].clone();
                    let value: i32 = value.into();

                    *next_index = value as usize;
                }
                Opcode::Return => return Ok(Exit::Return(JavaValue::Void)),
                Opcode::Sipush(x) => stack_frame.push_primitive::<i32>(*x as i32),
                Opcode::Swap => {
                    let value1 = stack_frame.pop();
                    let value2 = stack_frame.pop();

                    stack_frame.push(value1);
                    stack_frame.push(value2);
                }
                Opcode::Baload
                | Opcode::Caload
                | Opcode::Daload
                | Opcode::Faload
                | Opcode::Iaload
                | Opcode::Laload
                | Opcode::Saload
                | Opcode::Bastore
                | Opcode::Castore
                | Opcode::Dastore
                | Opcode::Fastore
                | Opcode::Iastore
                | Opcode::Lastore
                | Opcode::Sastore => {
                    if let Some(exit) = Self::access_array(opcode, stack_frame)? {
                        return Ok(exit);
                    }
                }
                Opcode::Getfield(_) | Opcode::Putfield(_) => {
                    // the first execution resolves the field in `execute`
                    let Some(field) = resolved_references.field(*next_index - 1) else {
                        return Ok(Exit::Suspend(opcode));
                    };
                    if let Some(exit) = Self::access_field(jvm, opcode, field, stack_frame)? {
                        return Ok(exit);
                    }
                }
                Opcode::Aaload
                | Opcode::Aastore
                | Opcode::Anewarray(_)
                | Opcode::Arraylength
                | Opcode::Getstatic(_)
                | Opcode::Invokeinterface(_, _, _)
                | Opcode::Invokespecial(_)
                | Opcode::Invokestatic(_)
                | Opcode::Invokevirtual(_)
                | Opcode::Ldc(_)
                | Opcode::LdcW(_)
                | Opcode::Ldc2W(_)
                | Opcode::Monitorenter
                | Opcode::Monitorexit
                | Opcode::Multianewarray(_, _)
                | Opcode::New(_)
                | Opcode::Newarray(_)
                | Opcode::Putstatic(_) => return Ok(Exit::Suspend(opcode)),
            }
        }
        panic!("Should not reach here")
    }

    // Out of line: inlined into the dispatch loop, its register needs push the loop's index and budget onto the stack.
    #[inline(never)]
    fn access_array(opcode: &Opcode, stack_frame: &mut StackFrame) -> Result<Option<Exit<'static>>> {
        match opcode {
            Opcode::Baload | Opcode::Caload | Opcode::Daload | Opcode::Faload | Opcode::Iaload | Opcode::Laload | Opcode::Saload => {
                // TODO type checking
                let index: i32 = stack_frame.pop_primitive();
                let array: Option<Box<dyn ClassInstance>> = stack_frame.pop().into();
                let Some(array) = array else {
                    return Ok(Some(Exit::Throw("java/lang/NullPointerException", "Array is null".into())));
                };
                if index < 0 {
                    return Ok(Some(Exit::Throw("java/lang/ArrayIndexOutOfBoundsException", format!("{}", index))));
                }

                // the events and errors of `Jvm::load_array`
                tracing::trace!("Load array {} at offset {index}", array.class_definition().name());
                tracing::trace!("Get array length {}", array.class_definition().name());
                let Some(array) = array.as_array_instance() else {
                    return Ok(Some(Exit::Throw("java/lang/IllegalArgumentException", "Not an array".into())));
                };
                let end = index as usize + 1;
                if end > array.length() {
                    return Ok(Some(Exit::Throw(
                        "java/lang/ArrayIndexOutOfBoundsException",
                        format!("{end} > {}", array.length()),
                    )));
                }

                let value = array.load(index as usize, 1)?.pop().unwrap();

                stack_frame.push(Self::to_stack_frame_type(value));
            }
            Opcode::Bastore | Opcode::Castore | Opcode::Dastore | Opcode::Fastore | Opcode::Iastore | Opcode::Lastore | Opcode::Sastore => {
                // TODO type checking
                let value = stack_frame.pop();
                let index: i32 = stack_frame.pop_primitive();
                let array: Option<Box<dyn ClassInstance>> = stack_frame.pop().into();
                let Some(mut array) = array else {
                    return Ok(Some(Exit::Throw("java/lang/NullPointerException", "Array is null".into())));
                };

                let Some(array) = array.as_array_instance_mut() else {
                    return Ok(Some(Exit::Throw("java/lang/IllegalArgumentException", "Not an array".into())));
                };

                if index as usize >= array.length() {
                    return Ok(Some(Exit::Throw("java/lang/ArrayIndexOutOfBoundsException", format!("{}", index))));
                }

                // operand stack has only integer, so convert it to the array's element type
                let value = match opcode {
                    Opcode::Bastore => {
                        // the event of `Jvm::array_element_type`
                        let class = array.class_definition();
                        tracing::trace!("Get array element type {}", class.name());
                        if JavaType::parse(&class.name()[1..]) == JavaType::Boolean {
                            JavaValue::Boolean(i32::from(value) & 1 != 0)
                        } else {
                            JavaValue::Byte(i32::from(value) as _)
                        }
                    }
                    Opcode::Castore => JavaValue::Char(i32::from(value) as _),
                    Opcode::Sastore => JavaValue::Short(i32::from(value) as _),
                    _ => value,
                };

                // the events of `Jvm::store_array`
                tracing::trace!("Store array {} at offset {index}", array.class_definition().name());
                tracing::trace!("Get array length {}", array.class_definition().name());
                array.store(index as usize, Box::new([value]))?;
            }
            _ => unreachable!(),
        }

        Ok(None)
    }

    // A getfield or putfield on a resolved field, run by the dispatch loop or by `execute` once the first execution resolves it.
    fn access_field(jvm: &Jvm, opcode: &Opcode, field: &ResolvedInstanceField, stack_frame: &mut StackFrame) -> Result<Option<Exit<'static>>> {
        match opcode {
            Opcode::Getfield(_) => {
                let instance: Option<Box<dyn ClassInstance>> = stack_frame.pop().into();
                let Some(instance) = instance else {
                    return Ok(Some(Exit::Throw("java/lang/NullPointerException", "null".into())));
                };

                let value = jvm.get_resolved_field(&*instance, field)?;

                stack_frame.push(Self::to_stack_frame_type(value));
            }
            Opcode::Putfield(x) => {
                let value = stack_frame.pop();
                let instance: Option<Box<dyn ClassInstance>> = stack_frame.pop().into();
                let Some(mut instance) = instance else {
                    return Ok(Some(Exit::Throw("java/lang/NullPointerException", "null".into())));
                };

                let value = Self::to_field_type(&x.as_field_ref().r#type, value);

                jvm.put_resolved_field(&mut instance, field, value)?;
            }
            _ => unreachable!(),
        }

        Ok(None)
    }

    async fn yield_now() {
        let mut yielded = false;
        poll_fn(|cx| {
            if yielded {
                return Poll::Ready(());
            }
            yielded = true;
            cx.waker().wake_by_ref();
            Poll::Pending
        })
        .await;
    }

    async fn find_exception_handler(jvm: &Jvm, exception: &dyn ClassInstance, code_attribute: &AttributeInfoCode, pc: u32) -> Option<u32> {
        for exception_table in &code_attribute.exception_table {
            if exception_table.start_pc <= pc as u16 && exception_table.end_pc > pc as u16 {
                if exception_table.catch_type.is_none() {
                    return Some(exception_table.handler_pc as _);
                }

                let catch_type = exception_table.catch_type.as_ref().unwrap();
                if jvm.is_instance(exception, catch_type) {
                    return Some(exception_table.handler_pc as _);
                }
            }
        }

        None
    }

    fn integer_condition<T>(stack_frame: &mut StackFrame, pred: T) -> bool
    where
        T: Fn(i32, i32) -> bool,
    {
        let value2 = stack_frame.pop_primitive();
        let value1 = stack_frame.pop_primitive();

        pred(value1, value2)
    }

    fn integer_condition_single<T>(stack_frame: &mut StackFrame, pred: T) -> bool
    where
        T: Fn(i32) -> bool,
    {
        let value = stack_frame.pop_primitive();

        pred(value)
    }

    fn extract_invoke_args(stack_frame: &mut StackFrame, method_type: &JavaType, include_receiver: bool) -> Vec<JavaValue> {
        let (param_types, _) = method_type.as_method();
        let receiver_count = usize::from(include_receiver);
        let mut args = stack_frame.pop_values(param_types.len() + receiver_count);
        for (value, param_type) in args[receiver_count..].iter_mut().zip(param_types) {
            *value = Self::to_field_type(param_type, mem::replace(value, JavaValue::Void));
        }
        args
    }

    fn push_invoke_result(stack_frame: &mut StackFrame, value: JavaValue) {
        match value {
            JavaValue::Void => {}
            _ => stack_frame.push(Self::to_stack_frame_type(value)),
        }
    }

    // operand stack has only integer for small number types, so convert it to the field type
    fn to_field_type(r#type: &JavaType, value: JavaValue) -> JavaValue {
        match r#type {
            JavaType::Boolean => JavaValue::Boolean(i32::from(value) & 1 != 0),
            JavaType::Byte => JavaValue::Byte(i32::from(value) as _),
            JavaType::Char => JavaValue::Char(i32::from(value) as _),
            JavaType::Short => JavaValue::Short(i32::from(value) as _),
            _ => value,
        }
    }

    // convert into stack frame type, which is always integer for number types
    fn to_stack_frame_type(value: JavaValue) -> JavaValue {
        match value {
            JavaValue::Boolean(x) => JavaValue::Int(x as _),
            JavaValue::Byte(x) => JavaValue::Int(x as _),
            JavaValue::Char(x) => JavaValue::Int(x as _),
            JavaValue::Short(x) => JavaValue::Int(x as _),
            _ => value,
        }
    }

    #[async_recursion::async_recursion]
    async fn new_multi_array(jvm: &Jvm, array_class: &str, dimensions: &[i32]) -> Result<Box<dyn ClassInstance>> {
        let mut array = jvm.instantiate_array(&array_class[1..], dimensions[0] as _).await?;

        if dimensions.len() > 1 {
            for i in 0..dimensions[0] {
                let element = Self::new_multi_array(jvm, &array_class[1..], &dimensions[1..]).await?;
                jvm.store_array(&mut array, i as _, [element]).await?;
            }
        }

        Ok(array)
    }
}

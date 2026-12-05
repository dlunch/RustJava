use alloc::{sync::Arc, vec::Vec};

use bytemuck::cast_vec;

use crate::{ClassInstance, Result, jvm::Jvm};

pub struct JavaIoInputStream;

impl JavaIoInputStream {
    pub async fn read_until_end(jvm: &Jvm, this: &Arc<dyn ClassInstance>) -> Result<Vec<u8>> {
        let mut buffer = Vec::new();

        let java_buffer = jvm.instantiate_array("B", 1024).await?;

        loop {
            let bytes_read: i32 = jvm
                .invoke_virtual(this, "java/io/InputStream", "read", "([B)I", (java_buffer.clone(),))
                .await?;

            if bytes_read == 0 || bytes_read == -1 {
                break;
            }

            buffer.resize(buffer.len() + bytes_read as usize, 0);
            let buffer_offset = buffer.len() - bytes_read as usize;
            java_buffer.as_array_instance().unwrap().read(0, &mut buffer[buffer_offset..])?;
        }

        Ok(cast_vec(buffer))
    }
}

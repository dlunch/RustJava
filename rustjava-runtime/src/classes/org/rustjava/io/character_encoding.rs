use alloc::{string::String as RustString, vec::Vec};

use bytemuck::{cast_slice, cast_vec};
use encoding_rs::EUC_KR;

use jvm::{Array, ClassInstanceRef, JavaChar, Jvm, Result, runtime::JavaLangString};
use jvm_class_proto::{java_class, java_methods};

use crate::{RuntimeContext, classes::java::lang::String};

#[derive(Clone, Copy)]
enum Encoding {
    Utf8,
    EucKr,
    Iso8859_1,
    UsAscii,
}

impl Encoding {
    /// Resolves a canonical name or alias case-insensitively, treating `_` and `-` alike.
    fn for_name(name: &str) -> Option<Self> {
        Some(match name.to_ascii_uppercase().replace('_', "-").as_str() {
            "UTF-8" | "UTF8" => Self::Utf8,
            "EUC-KR" | "EUCKR" | "KS-C-5601-1987" | "KSC5601" | "KSC5601-1987" | "MS949" | "CP949" => Self::EucKr,
            // Java SE "Supported Encodings" aliases of ISO-8859-1
            "ISO-8859-1" | "ISO8859-1" | "ISO-8859-1:1987" | "8859-1" | "819" | "L1" | "LATIN1" | "ISO-IR-100" | "CP819" | "IBM819" | "IBM-819"
            | "CSISOLATIN1" => Self::Iso8859_1,
            "US-ASCII" | "ASCII" => Self::UsAscii,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::EucKr => "EUC-KR",
            Self::Iso8859_1 => "ISO-8859-1",
            Self::UsAscii => "US-ASCII",
        }
    }
}

// class org.rustjava.io.CharacterEncoding
#[java_class(name = "org/rustjava/io/CharacterEncoding", public, final)]
pub struct CharacterEncoding;

#[java_methods]
impl CharacterEncoding {
    /// The canonical name of the encoding that `name` names, or null if it is not supported.
    #[method(public, static)]
    async fn canonical_name(jvm: &Jvm, _: &mut RuntimeContext, name: ClassInstanceRef<String>) -> Result<ClassInstanceRef<String>> {
        tracing::debug!("org.rustjava.io.CharacterEncoding::canonicalName({name:?})");

        let name = JavaLangString::to_rust_string(jvm, &name).await?;
        let Some(encoding) = Encoding::for_name(&name) else {
            return Ok(None.into());
        };
        Ok(JavaLangString::from_rust_string(jvm, encoding.name()).await?.into())
    }

    #[method(public, static)]
    async fn decode(
        jvm: &Jvm,
        _: &mut RuntimeContext,
        encoding: ClassInstanceRef<String>,
        bytes: ClassInstanceRef<Array<i8>>,
        offset: i32,
        length: i32,
    ) -> Result<ClassInstanceRef<Array<JavaChar>>> {
        tracing::debug!("org.rustjava.io.CharacterEncoding::decode({encoding:?}, {bytes:?}, {offset}, {length})");

        let encoding = Self::encoding(jvm, &encoding).await?;
        let bytes: Vec<i8> = jvm.load_array(&bytes, offset as _, length as _).await?;
        let bytes: &[u8] = cast_slice(&bytes);
        let string: RustString = match encoding {
            Encoding::Utf8 => RustString::from_utf8_lossy(bytes).into_owned(),
            Encoding::EucKr => EUC_KR.decode_without_bom_handling(bytes).0.into_owned(),
            Encoding::Iso8859_1 => bytes.iter().map(|&byte| char::from(byte)).collect(),
            Encoding::UsAscii => bytes
                .iter()
                .map(|&byte| {
                    if byte.is_ascii() {
                        char::from(byte)
                    } else {
                        char::REPLACEMENT_CHARACTER
                    }
                })
                .collect(),
        };

        let chars: Vec<JavaChar> = string.encode_utf16().collect();
        let array = jvm.instantiate_array("C", chars.len()).await?;
        jvm.store_array(&array, 0, chars).await?;

        Ok(array.into())
    }

    #[method(public, static)]
    async fn encode(
        jvm: &Jvm,
        _: &mut RuntimeContext,
        encoding: ClassInstanceRef<String>,
        string: ClassInstanceRef<String>,
    ) -> Result<ClassInstanceRef<Array<i8>>> {
        tracing::debug!("org.rustjava.io.CharacterEncoding::encode({encoding:?}, {string:?})");

        let encoding = Self::encoding(jvm, &encoding).await?;
        let string = JavaLangString::to_rust_string(jvm, &string).await?;
        let bytes: Vec<u8> = match encoding {
            Encoding::Utf8 => string.into_bytes(),
            Encoding::EucKr => EUC_KR.encode(&string).0.into_owned(),
            Encoding::Iso8859_1 => string.chars().map(|c| u8::try_from(c).unwrap_or(b'?')).collect(),
            Encoding::UsAscii => string.chars().map(|c| if c.is_ascii() { c as u8 } else { b'?' }).collect(),
        };

        let array = jvm.instantiate_array("B", bytes.len()).await?;
        jvm.store_array(&array, 0, cast_vec::<u8, i8>(bytes)).await?;

        Ok(array.into())
    }

    async fn encoding(jvm: &Jvm, name: &ClassInstanceRef<String>) -> Result<Encoding> {
        let name = JavaLangString::to_rust_string(jvm, name).await?;
        match Encoding::for_name(&name) {
            Some(encoding) => Ok(encoding),
            None => Err(jvm.exception("java/io/UnsupportedEncodingException", &name).await),
        }
    }
}

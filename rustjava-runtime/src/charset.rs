use alloc::{string::String, vec::Vec};

use encoding_rs::EUC_KR;

/// A byte encoding that Java APIs taking a charset name can convert with.
#[derive(Clone, Copy, Eq, PartialEq)]
pub enum Charset {
    Utf8,
    EucKr,
    Iso8859_1,
    UsAscii,
}

impl Charset {
    /// Resolves a canonical name or alias case-insensitively, treating `_` and `-` alike.
    pub fn for_name(name: &str) -> Option<Self> {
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

    pub fn name(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::EucKr => "EUC-KR",
            Self::Iso8859_1 => "ISO-8859-1",
            Self::UsAscii => "US-ASCII",
        }
    }

    pub fn decode(self, bytes: &[u8]) -> String {
        match self {
            Self::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
            Self::EucKr => EUC_KR.decode_without_bom_handling(bytes).0.into_owned(),
            Self::Iso8859_1 => bytes.iter().map(|&byte| char::from(byte)).collect(),
            Self::UsAscii => bytes
                .iter()
                .map(|&byte| {
                    if byte.is_ascii() {
                        char::from(byte)
                    } else {
                        char::REPLACEMENT_CHARACTER
                    }
                })
                .collect(),
        }
    }

    pub fn encode(self, string: &str) -> Vec<u8> {
        match self {
            Self::Utf8 => string.as_bytes().to_vec(),
            Self::EucKr => EUC_KR.encode(string).0.into_owned(),
            Self::Iso8859_1 => string.chars().map(|c| u8::try_from(c).unwrap_or(b'?')).collect(),
            Self::UsAscii => string.chars().map(|c| if c.is_ascii() { c as u8 } else { b'?' }).collect(),
        }
    }
}

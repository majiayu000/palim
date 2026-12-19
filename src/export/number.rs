pub(super) fn normalized_addition_number(number: &serde_json::Number) -> bool {
    #[cfg(feature = "exact-numbers")]
    {
        normalized_number(number.as_str())
    }
    #[cfg(not(feature = "exact-numbers"))]
    {
        use std::fmt::{self, Write};

        // Default integers and finite floats fit on the stack. If another
        // dependency enables arbitrary_precision, keep the same check for
        // longer lexemes instead of assuming the representation is primitive.
        #[derive(Default)]
        struct ShortNumber {
            bytes: [u8; 32],
            used: usize,
        }

        impl Write for ShortNumber {
            fn write_str(&mut self, text: &str) -> fmt::Result {
                let end = self.used + text.len();
                let dest = self.bytes.get_mut(self.used..end).ok_or(fmt::Error)?;
                dest.copy_from_slice(text.as_bytes());
                self.used = end;
                Ok(())
            }
        }

        let mut short = ShortNumber::default();
        if write!(short, "{number}").is_ok() {
            normalized_number_bytes(&short.bytes[..short.used])
        } else {
            normalized_number(&number.to_string())
        }
    }
}

// Under arbitrary_precision, serde_json keeps decimal digits but lowercases E,
// adds an exponent sign and preserves -0. Only skip its parser
// for strings it would leave byte-for-byte unchanged; everything else still
// uses that parser, including invalid from_string_unchecked payloads.
pub(super) fn normalized_number(raw: &str) -> bool {
    normalized_number_bytes(raw.as_bytes())
}

fn normalized_number_bytes(mut bytes: &[u8]) -> bool {
    if let Some(rest) = bytes.strip_prefix(b"-") {
        bytes = rest;
    }
    match bytes.first() {
        Some(b'0') => bytes = &bytes[1..],
        Some(b'1'..=b'9') => {
            bytes = &bytes[1..];
            while bytes.first().is_some_and(u8::is_ascii_digit) {
                bytes = &bytes[1..];
            }
        }
        _ => return false,
    }
    if let Some(rest) = bytes.strip_prefix(b".") {
        bytes = rest;
        if !bytes.first().is_some_and(u8::is_ascii_digit) {
            return false;
        }
        while bytes.first().is_some_and(u8::is_ascii_digit) {
            bytes = &bytes[1..];
        }
    }
    if let Some(rest) = bytes.strip_prefix(b"e") {
        bytes = rest;
        match bytes.first() {
            Some(b'+' | b'-') => bytes = &bytes[1..],
            _ => return false,
        }
        if !bytes.first().is_some_and(u8::is_ascii_digit) {
            return false;
        }
        while bytes.first().is_some_and(u8::is_ascii_digit) {
            bytes = &bytes[1..];
        }
    }
    bytes.is_empty()
}

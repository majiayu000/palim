use super::bytes;
use crate::Error;

fn numeric_token(token: &str) -> bool {
    !token.is_empty() && token.bytes().all(|byte| byte.is_ascii_digit())
}

// JSON string serialization is additive across token boundaries; slash and
// tilde are not JSON-escaped. Count the separator and token without materializing
// a shortened pointer, retaining the conservative numeric-token lower bound.
pub(super) fn path_minimum(path: &str) -> Result<usize, Error> {
    let mut cost = 0;
    for token in path.split('/').skip(1) {
        cost += if numeric_token(token) {
            2
        } else {
            bytes(&token)? - 1
        };
    }
    Ok(cost)
}

pub(super) fn key_minimum(key: &str) -> Result<usize, Error> {
    if numeric_token(key) {
        return Ok(2);
    }
    // Each escaped pointer character adds one ASCII byte. The JSON
    // serializer still measures control characters, quotes and UTF-8.
    let escaped = key.bytes().filter(|b| matches!(b, b'~' | b'/')).count();
    Ok(bytes(&key)? - 1 + escaped)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pointer;
    use json_patch::jsonptr::Pointer;

    #[test]
    fn costs_equal_the_serialized_pointer_reference() {
        let tokens = [
            "",
            "0",
            "001",
            "12345678901234567890",
            "-0",
            "１２",
            "a",
            "~",
            "/",
            "~/",
            "\\",
            "\"",
            "\n",
            "\t",
            "\u{0000}",
            "é",
            "🦀",
        ];
        for a in tokens {
            let expected = if numeric_token(a) {
                2
            } else {
                bytes(&pointer("", a)).unwrap() - 2
            };
            assert_eq!(key_minimum(a).unwrap(), expected, "{a:?}");
            for b in tokens {
                for c in tokens {
                    let path = pointer(&pointer(&pointer("", a), b), c);
                    assert!(Pointer::parse(&path).is_ok());
                    let mut reference = String::new();
                    for segment in path.split('/').skip(1) {
                        reference.push('/');
                        reference.push_str(if numeric_token(segment) { "0" } else { segment });
                    }
                    assert_eq!(
                        path_minimum(&path).unwrap(),
                        bytes(&reference).unwrap() - 2,
                        "{path:?}"
                    );
                }
            }
        }
        assert_eq!(path_minimum("").unwrap(), 0);
    }
}

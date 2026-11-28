//! A JSON reader that also accepts a document cut off part way.
//!
//! The hook scripts send at most the first 16 KiB of each event, so a large
//! tool result arrives truncated. Every field the office needs comes before
//! the bulky ones, so whatever was read before the cut is kept: an unfinished
//! string keeps its text so far, unfinished objects and arrays keep the members
//! read, and a member whose value had not started is dropped.

use serde_json::{Map, Number, Value};

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    depth: usize,
}

/// Ran out of input: the caller keeps what it has.
struct End;

const MAX_DEPTH: usize = 64;

/// Reads `bytes` as JSON, completing a truncated document. `None` when the
/// text is not JSON at all.
pub fn parse(bytes: &[u8]) -> Option<Value> {
    if let Ok(value) = serde_json::from_slice(bytes) {
        return Some(value);
    }
    let mut reader = Reader { bytes, at: 0, depth: 0 };
    reader.skip_space();
    match reader.value() {
        Ok(Some(value)) => Some(value),
        Ok(None) | Err(End) => None,
    }
}

impl Reader<'_> {
    fn skip_space(&mut self) {
        while self.at < self.bytes.len() && self.bytes[self.at].is_ascii_whitespace() {
            self.at += 1;
        }
    }

    fn peek(&self) -> Result<u8, End> {
        self.bytes.get(self.at).copied().ok_or(End)
    }

    /// A value, `Ok(None)` for malformed input, `Err(End)` when the input
    /// ends before the value starts.
    fn value(&mut self) -> Result<Option<Value>, End> {
        self.skip_space();
        match self.peek()? {
            b'{' => Ok(self.object()),
            b'[' => Ok(self.array()),
            b'"' => Ok(Some(Value::String(self.string()))),
            b't' | b'f' | b'n' => Ok(self.word()),
            b'-' | b'0'..=b'9' => Ok(self.number()),
            _ => Ok(None),
        }
    }

    fn object(&mut self) -> Option<Value> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return None;
        }
        self.at += 1;
        let mut map = Map::new();
        loop {
            self.skip_space();
            match self.peek() {
                Err(End) => break,
                Ok(b'}') => {
                    self.at += 1;
                    break;
                }
                Ok(b',') => {
                    self.at += 1;
                    continue;
                }
                Ok(b'"') => {}
                Ok(_) => return None,
            }
            let key = self.string();
            self.skip_space();
            match self.peek() {
                Ok(b':') => self.at += 1,
                Err(End) => break,
                Ok(_) => return None,
            }
            match self.value() {
                Ok(Some(value)) => {
                    map.insert(key, value);
                }
                Ok(None) => return None,
                Err(End) => break,
            }
        }
        self.depth -= 1;
        Some(Value::Object(map))
    }

    fn array(&mut self) -> Option<Value> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return None;
        }
        self.at += 1;
        let mut items = Vec::new();
        loop {
            self.skip_space();
            match self.peek() {
                Err(End) => break,
                Ok(b']') => {
                    self.at += 1;
                    break;
                }
                Ok(b',') => {
                    self.at += 1;
                    continue;
                }
                Ok(_) => {}
            }
            match self.value() {
                Ok(Some(value)) => items.push(value),
                Ok(None) => return None,
                Err(End) => break,
            }
        }
        self.depth -= 1;
        Some(Value::Array(items))
    }

    /// A string starting at the opening quote; ends early with the input.
    fn string(&mut self) -> String {
        self.at += 1;
        let mut out: Vec<u8> = Vec::new();
        while self.at < self.bytes.len() {
            let byte = self.bytes[self.at];
            self.at += 1;
            match byte {
                b'"' => break,
                b'\\' => {
                    let Some(&escape) = self.bytes.get(self.at) else { break };
                    self.at += 1;
                    match escape {
                        b'n' => out.push(b'\n'),
                        b't' => out.push(b'\t'),
                        b'r' => out.push(b'\r'),
                        b'b' | b'f' => {}
                        b'u' => {
                            let Some(code) = self.hex4() else {
                                // An escape cut short can only be the end of the input.
                                self.at = self.bytes.len();
                                break;
                            };
                            let ch = if (0xD800..0xDC00).contains(&code) {
                                let low = (self.bytes.get(self.at) == Some(&b'\\')
                                    && self.bytes.get(self.at + 1) == Some(&b'u'))
                                .then(|| {
                                    self.at += 2;
                                    self.hex4()
                                })
                                .flatten();
                                match low {
                                    Some(low @ 0xDC00..=0xDFFF) => {
                                        char::from_u32(0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00))
                                    }
                                    _ => None,
                                }
                            } else {
                                char::from_u32(code)
                            };
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.unwrap_or('\u{FFFD}').encode_utf8(&mut buf).as_bytes());
                        }
                        other => out.push(other),
                    }
                }
                other => out.push(other),
            }
        }
        // A cut can split a multi-byte character; drop the broken tail.
        match String::from_utf8(out) {
            Ok(text) => text,
            Err(error) => {
                let valid = error.utf8_error().valid_up_to();
                let mut bytes = error.into_bytes();
                bytes.truncate(valid);
                String::from_utf8(bytes).unwrap_or_default()
            }
        }
    }

    fn hex4(&mut self) -> Option<u32> {
        let digits = self.bytes.get(self.at..self.at + 4)?;
        let text = std::str::from_utf8(digits).ok()?;
        let code = u32::from_str_radix(text, 16).ok()?;
        self.at += 4;
        Some(code)
    }

    fn word(&mut self) -> Option<Value> {
        for (word, value) in [("true", Value::Bool(true)), ("false", Value::Bool(false)), ("null", Value::Null)] {
            let end = (self.at + word.len()).min(self.bytes.len());
            if word.as_bytes().starts_with(&self.bytes[self.at..end]) {
                self.at = end;
                return Some(value);
            }
        }
        None
    }

    fn number(&mut self) -> Option<Value> {
        let start = self.at;
        while self.at < self.bytes.len()
            && matches!(self.bytes[self.at], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9')
        {
            self.at += 1;
        }
        let text = std::str::from_utf8(&self.bytes[start..self.at]).ok()?;
        if let Ok(int) = text.parse::<i64>() {
            return Some(Value::Number(int.into()));
        }
        text.parse::<f64>().ok().and_then(Number::from_f64).map(Value::Number).or(Some(Value::Null))
    }
}

#[cfg(test)]
mod tests {
    use super::parse;
    use serde_json::json;

    #[test]
    fn reads_complete_documents() {
        assert_eq!(parse(br#"{"a":1,"b":[true,null],"c":"x"}"#), Some(json!({"a":1,"b":[true,null],"c":"x"})));
    }

    #[test]
    fn keeps_what_came_before_a_cut() {
        let full = br#"{"session_id":"s1","hook_event_name":"PostToolUse","tool_name":"Bash","tool_input":{"command":"cargo test"},"tool_response":"running 12 tests"}"#;
        for cut in 1..full.len() {
            let value = parse(&full[..cut]).expect("a prefix of an object is an object");
            assert!(value.is_object());
        }
        let value = parse(&full[..full.len() - 8]).unwrap();
        assert_eq!(value["session_id"], "s1");
        assert_eq!(value["tool_input"]["command"], "cargo test");
        assert_eq!(value["tool_response"], "running 12");
    }

    #[test]
    fn drops_a_member_whose_value_never_started() {
        assert_eq!(parse(br#"{"a":"b","c":"#), Some(json!({"a":"b"})));
        assert_eq!(parse(br#"{"a":"b","c"#), Some(json!({"a":"b"})));
    }

    #[test]
    fn cuts_inside_multibyte_characters_and_escapes_cleanly() {
        let text = "{\"prompt\":\"修复测试\"}".as_bytes();
        let value = parse(&text[..text.len() - 4]).unwrap();
        assert_eq!(value["prompt"], "修复测");
        assert_eq!(parse(br#"{"p":"a\u4f6"#), Some(json!({"p":"a"})));
        assert_eq!(parse(br#"{"p":"\ud83d\ude00"}"#), Some(json!({"p":"😀"})));
    }

    #[test]
    fn refuses_text_that_is_not_json() {
        assert_eq!(parse(b"hello"), None);
        assert_eq!(parse(b""), None);
        assert_eq!(parse(b"{\"a\" 1}"), None);
    }
}

use serde::de::IgnoredAny;

const INDENT: &str = "  ";

pub fn pretty_json(text: &str) -> Option<String> {
    let text = text.trim();
    if !text.starts_with(['{', '[']) || serde_json::from_str::<IgnoredAny>(text).is_err() {
        return None;
    }
    let mut out = String::with_capacity(text.len() * 2);
    let mut depth = 0usize;
    let mut quoted = false;
    let mut escaped = false;
    let mut opened = false;
    for character in text.chars() {
        if quoted {
            out.push(character);
            quoted = escaped || character != '"';
            escaped = !escaped && character == '\\';
            continue;
        }
        if character.is_ascii_whitespace() {
            continue;
        }
        let closes = matches!(character, '}' | ']');
        if closes {
            depth = depth.saturating_sub(1);
        }
        if opened != closes {
            break_line(&mut out, depth);
        }
        opened = matches!(character, '{' | '[');
        out.push(character);
        match character {
            '"' => quoted = true,
            '{' | '[' => depth += 1,
            ',' => break_line(&mut out, depth),
            ':' => out.push(' '),
            _ => {}
        }
    }
    Some(out)
}

fn break_line(out: &mut String, depth: usize) {
    out.push('\n');
    out.extend(std::iter::repeat_n(INDENT, depth));
}

#[cfg(test)]
mod tests {
    use super::pretty_json;

    #[test]
    fn indents_without_touching_numbers_or_strings() {
        let source = r#"{"big":12345678901234567891,"exact":0.10000000000000000001,"a":[1.0e+2,{}],"s":"{ \"x\", : ]\\"}"#;
        let expected = r#"{
  "big": 12345678901234567891,
  "exact": 0.10000000000000000001,
  "a": [
    1.0e+2,
    {}
  ],
  "s": "{ \"x\", : ]\\"
}"#;
        assert_eq!(pretty_json(source).as_deref(), Some(expected));
        assert_eq!(pretty_json(expected).as_deref(), Some(expected));
    }

    #[test]
    fn leaves_anything_that_is_not_an_object_or_array_alone() {
        for text in ["", "12", "\"a\"", "{broken", "[1,]", "{a,b}", "[1] 2"] {
            assert_eq!(pretty_json(text), None, "{text}");
        }
        assert_eq!(pretty_json(" [] ").as_deref(), Some("[]"));
    }
}

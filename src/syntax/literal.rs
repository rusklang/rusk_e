pub(crate) fn decode_char(text: &str) -> Result<u8, &'static str> {
    let bytes = text.as_bytes();
    match &bytes[1..bytes.len() - 1] {
        [b'\\', escape] => decode_escape(*escape).ok_or("unsupported character escape"),
        [c] if c.is_ascii() => Ok(*c),
        _ => Err("Char requires one ASCII character"),
    }
}

pub(crate) fn decode_str(text: &str) -> Result<Vec<u8>, &'static str> {
    if !text.is_ascii() {
        return Err("Str requires ASCII characters");
    }
    let mut source = text.as_bytes()[1..text.len() - 1].iter().copied();
    let mut bytes = Vec::new();
    while let Some(byte) = source.next() {
        if byte == b'\\' {
            let escape = source.next().ok_or("unsupported string escape")?;
            let decoded = match escape {
                b'/' => b'/',
                b'b' => 8,
                b'f' => 12,
                b'u' => {
                    let mut value = 0;
                    for _ in 0..4 {
                        let digit = source
                            .next()
                            .and_then(|b| char::from(b).to_digit(16))
                            .ok_or("expected four hexadecimal digits after \\u")?;
                        value = value * 16 + digit;
                    }
                    if value > 127 {
                        return Err("Str requires ASCII characters");
                    }
                    value as u8
                }
                _ => decode_escape(escape).ok_or("unsupported string escape")?,
            };
            bytes.push(decoded);
        } else {
            bytes.push(byte);
        }
    }
    Ok(bytes)
}

fn decode_escape(byte: u8) -> Option<u8> {
    match byte {
        b'n' => Some(b'\n'),
        b'r' => Some(b'\r'),
        b't' => Some(b'\t'),
        b'0' => Some(b'\0'),
        b'\\' | b'\'' | b'"' => Some(byte),
        _ => None,
    }
}

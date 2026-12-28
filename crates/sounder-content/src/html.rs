//! Minimal, allocation-light HTML helpers for scraping one known page layout.
//! No DOM, no script execution; everything is best-effort and never panics.

/// Decode the common named entities plus decimal/hex numeric references.
pub(crate) fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let after = &rest[pos + 1..];
        let end = after.char_indices().take(12).find(|&(_, c)| c == ';').map(|(i, _)| i);
        let decoded = end.and_then(|end| decode_entity(&after[..end]).map(|ch| (ch, end)));
        match decoded {
            Some((ch, end)) => {
                out.push(ch);
                rest = &after[end + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

fn decode_entity(name: &str) -> Option<char> {
    if let Some(num) = name.strip_prefix('#') {
        let code = match num.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => num.parse::<u32>().ok()?,
        };
        return char::from_u32(code).filter(|c| *c != '\0');
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        "eacute" => 'é',
        "aacute" => 'á',
        "iacute" => 'í',
        "oacute" => 'ó',
        "uacute" => 'ú',
        "ntilde" => 'ñ',
        "ccedil" => 'ç',
        "atilde" => 'ã',
        "otilde" => 'õ',
        "uuml" => 'ü',
        "ouml" => 'ö',
        _ => return None,
    })
}

/// Collapse runs of whitespace and trim.
pub(crate) fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// All start tags `<name …>` (case-insensitive), as raw slices including `<` and `>`.
/// Quoted attribute values may contain `>`.
pub(crate) fn start_tags<'a>(html: &'a str, name: &str) -> Vec<&'a str> {
    let lower = html.to_ascii_lowercase();
    let pat = format!("<{}", name.to_ascii_lowercase());
    let bytes = html.as_bytes();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(rel) = lower.get(from..).and_then(|s| s.find(&pat)) {
        let start = from + rel;
        let after = start + pat.len();
        if !matches!(bytes.get(after), Some(b' ' | b'\t' | b'\n' | b'\r' | b'/' | b'>')) {
            from = after;
            continue;
        }
        let mut quote: Option<u8> = None;
        let mut end = None;
        for (i, &b) in bytes[after..].iter().enumerate() {
            match quote {
                Some(q) if b == q => quote = None,
                Some(_) => {}
                None if b == b'"' || b == b'\'' => quote = Some(b),
                None if b == b'>' => {
                    end = Some(after + i + 1);
                    break;
                }
                None => {}
            }
        }
        let Some(end) = end else { break };
        out.push(&html[start..end]);
        from = end;
    }
    out
}

/// Attributes of a start tag (names lower-cased, values entity-decoded; valueless attributes
/// get an empty value).
pub(crate) fn tag_attrs(tag: &str) -> Vec<(String, String)> {
    let inner = tag.trim_start_matches('<').trim_end_matches('>');
    let bytes = inner.as_bytes();
    let mut i = bytes.iter().position(|b| b.is_ascii_whitespace() || *b == b'/').unwrap_or(bytes.len());
    let mut out = Vec::new();
    while i < bytes.len() {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() && bytes[i] != b'=' && bytes[i] != b'/' {
            i += 1;
        }
        if name_start == i {
            i += 1;
            continue;
        }
        let name = inner[name_start..i].to_ascii_lowercase();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < bytes.len() && bytes[i] == b'=' {
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < bytes.len() && (bytes[i] == b'"' || bytes[i] == b'\'') {
                let q = bytes[i];
                let v_start = i + 1;
                let v_end = bytes[v_start..].iter().position(|b| *b == q).map_or(bytes.len(), |p| v_start + p);
                value = decode_entities(&inner[v_start..v_end]);
                i = (v_end + 1).min(bytes.len());
            } else {
                let v_start = i;
                while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                value = decode_entities(&inner[v_start..i]);
            }
        }
        out.push((name, value));
    }
    out
}

/// Value of attribute `name` on a start tag.
pub(crate) fn attr(tag: &str, name: &str) -> Option<String> {
    tag_attrs(tag).into_iter().find(|(k, _)| k == name).map(|(_, v)| v)
}

/// `content` of `<meta property|name="key" content="…">`.
pub(crate) fn meta_content(html: &str, key: &str) -> Option<String> {
    start_tags(html, "meta").into_iter().find_map(|tag| {
        let attrs = tag_attrs(tag);
        let matches = attrs.iter().any(|(k, v)| (k == "property" || k == "name") && v.eq_ignore_ascii_case(key));
        if !matches {
            return None;
        }
        attrs.into_iter().find(|(k, _)| k == "content").map(|(_, v)| collapse_ws(&v)).filter(|v| !v.is_empty())
    })
}

/// Text between the end of `open_tag_end` and the next `</name`.
fn text_until_close(html: &str, from: usize, name: &str) -> Option<String> {
    let lower = html.get(from..)?.to_ascii_lowercase();
    let end = lower.find(&format!("</{}", name.to_ascii_lowercase()))?;
    let raw = html.get(from..from + end)?;
    let text = collapse_ws(&decode_entities(&strip_tags(raw)));
    (!text.is_empty()).then_some(text)
}

/// Document `<title>` text.
pub(crate) fn title(html: &str) -> Option<String> {
    let tag = start_tags(html, "title").into_iter().next()?;
    let from = offset_of(html, tag)? + tag.len();
    text_until_close(html, from, "title")
}

/// Text content of the first `<tag id="id">`.
pub(crate) fn element_text_by_id(html: &str, tag_name: &str, id: &str) -> Option<String> {
    let tag = start_tags(html, tag_name).into_iter().find(|t| attr(t, "id").as_deref() == Some(id))?;
    let from = offset_of(html, tag)? + tag.len();
    text_until_close(html, from, tag_name)
}

/// Remove `<…>` markup.
pub(crate) fn strip_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for ch in s.chars() {
        match ch {
            '<' => in_tag = true,
            '>' if in_tag => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out
}

/// Byte offset of a sub-slice obtained from `html`.
fn offset_of(html: &str, sub: &str) -> Option<usize> {
    let start = (sub.as_ptr() as usize).checked_sub(html.as_ptr() as usize)?;
    (start + sub.len() <= html.len()).then_some(start)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entities() {
        assert_eq!(decode_entities("Tom &amp; Jerry &#39;hi&#x27; &quot;x&quot; &bogus; & done"), "Tom & Jerry 'hi' \"x\" &bogus; & done");
        assert_eq!(decode_entities("&#128514;"), "😂");
        assert_eq!(decode_entities("&#0;"), "&#0;");
    }

    #[test]
    fn tags_and_attrs() {
        let html = r#"<META content="a > b" property='og:title'><meta name=description content=plain><Title> Hi &amp; bye </Title>
            <h1 class="x" id="t">The <b>Title</b></h1><button data-url="/m.mp3" disabled>"#;
        assert_eq!(meta_content(html, "og:title").as_deref(), Some("a > b"));
        assert_eq!(meta_content(html, "description").as_deref(), Some("plain"));
        assert_eq!(title(html).as_deref(), Some("Hi & bye"));
        assert_eq!(element_text_by_id(html, "h1", "t").as_deref(), Some("The Title"));
        let button = start_tags(html, "button")[0];
        assert_eq!(attr(button, "data-url").as_deref(), Some("/m.mp3"));
        assert_eq!(attr(button, "disabled").as_deref(), Some(""));
        assert!(start_tags("<metadata>", "meta").is_empty());
        assert!(start_tags("<meta content='unterminated", "meta").is_empty());
    }
}

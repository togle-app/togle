//! Codex text elements refer to UTF-8 byte ranges. Leave ordinary words
//! and literal marker examples intact when the references do not match.
use serde_json::Value;

fn number(marker: &str, count: usize) -> Option<usize> {
    let n = marker
        .strip_prefix("[Image #")?
        .strip_suffix(']')?
        .parse()
        .ok()?;
    ((1..=count).contains(&n) && marker == format!("[Image #{n}]")).then_some(n)
}

fn remove(text: &str, ranges: &[(usize, usize)]) -> String {
    let mut result = String::new();
    let mut at = 0;
    for &(start, end) in ranges {
        if start < at {
            continue;
        }
        result.push_str(&text[at..start]);
        at = end;
        if (result.is_empty() || result.ends_with(' ')) && text[at..].starts_with(' ') {
            at += 1;
        }
    }
    result.push_str(&text[at..]);
    result
}

pub(super) fn words(blocks: &[(&str, &Value)], count: usize) -> String {
    let mut words = Vec::new();
    let mut elements = false;
    let mut used = vec![false; count + 1];
    for &(text, block) in blocks {
        let mut ranges = Vec::new();
        for element in block["text_elements"]
            .as_array()
            .or_else(|| block["textElements"].as_array())
            .into_iter()
            .flatten()
        {
            elements = true;
            let bytes = element.get("byte_range").unwrap_or(&element["byteRange"]);
            let offset = |key: &str| bytes[key].as_u64().and_then(|n| usize::try_from(n).ok());
            let (Some(start), Some(end)) = (offset("start"), offset("end")) else {
                continue;
            };
            let Some(marker) = text.get(start..end) else {
                continue;
            };
            if !element["placeholder"].is_null() && element["placeholder"] != marker {
                continue;
            }
            if let Some(index) = number(marker, count)
                && !used[index]
                && ranges.last().is_none_or(|&(_, last)| last <= start)
            {
                used[index] = true;
                ranges.push((start, end));
            }
        }
        words.push(remove(text, &ranges));
    }
    let text = words.join("\n");
    if elements {
        return text;
    }
    // Older CLIs have no ranges. Accept a complete ordered sequence only,
    // starting with a leading chip. Later chips can follow words.
    let text = text.trim();
    if !text.starts_with("[Image #1]") {
        return text.to_owned();
    }
    let mut ranges = Vec::new();
    let mut after = 0;
    for index in 1..=count {
        let marker = format!("[Image #{index}]");
        let Some(offset) = text[after..].find(&marker) else {
            return text.to_owned();
        };
        let start = after + offset;
        after = start + marker.len();
        ranges.push((start, after));
    }
    remove(text, &ranges)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_the_numbered_chip_at_a_valid_unicode_offset_is_removed() {
        let text = "赤 [Image #2] and [Image #2]";
        let block = json!({"text_elements":[
            {"byte_range":{"start":1,"end":4}},
            {"byte_range":{"start":4,"end":14},"placeholder":"[Image #2]"}
        ]});
        assert_eq!(words(&[(text, &block)], 2), "赤 and [Image #2]");
        assert_eq!(words(&[(text, &block)], 1), text);
        let old = "[Image #1] blue [Image #2] green";
        assert_eq!(words(&[(old, &Value::Null)], 2), "blue green");
        assert_eq!(
            words(&[("literal [Image #1]", &Value::Null)], 1),
            "literal [Image #1]"
        );
    }
}

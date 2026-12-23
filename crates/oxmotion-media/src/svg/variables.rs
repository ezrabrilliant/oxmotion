//! CSS variables. Icons of design systems use them: `fill="var(--icon-color, #222)"`.

use std::collections::HashMap;

/// How deep variables can refer to each other.
const MAX_DEPTH: u32 = 8;

/// How many bytes the values can add to the text. Variables that refer to others twice could
/// otherwise make a small file fill the memory.
const MAX_GROWTH: usize = 16 << 20;

/// The text with a value in the place of each `var(…)`: the variable's, or else the one after
/// the comma.
pub(super) fn replaced(mut text: String) -> String {
    if !text.contains("var(") {
        return text;
    }
    let values: HashMap<String, String> = definitions(&text);
    let max_length = text.len() + MAX_GROWTH;
    for _ in 0..MAX_DEPTH {
        let Some(next) = replace_once(&text, &values, max_length) else {
            break;
        };
        text = next;
    }
    text
}

/// The variables that the text sets, as in `--icon-color: #222;`. Of several values, the first
/// one counts: the others are usually for dark mode.
fn definitions(text: &str) -> HashMap<String, String> {
    let mut values = HashMap::new();
    for (start, _) in text.match_indices("--") {
        let rest = &text[start..];
        let name = &rest[..name_length(rest)];
        let Some(value) = rest[name.len()..].trim_start().strip_prefix(':') else {
            continue;
        };
        let end = value.find([';', '}', '"', '\'', '<']);
        let value = value[..end.unwrap_or(value.len())].trim();
        if name.len() > 2 && !value.is_empty() {
            values
                .entry(name.to_string())
                .or_insert_with(|| value.to_string());
        }
    }
    values
}

/// Replaces what isn't inside of another `var(…)`, or returns `None` if there is nothing or if
/// the text would get too long.
fn replace_once(text: &str, values: &HashMap<String, String>, max_length: usize) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find("var(") {
        let inside = &rest[start + 4..];
        let end = closing(inside);
        let (name, fallback) = match inside[..end].split_once(',') {
            Some((name, fallback)) => (name.trim(), Some(fallback.trim())),
            None => (inside[..end].trim(), None),
        };
        let value = values.get(name).map(String::as_str).or(fallback);
        out.push_str(&rest[..start]);
        // Without a value, a colour is that of the element around it.
        out.push_str(value.filter(|v| !v.is_empty()).unwrap_or("inherit"));
        let after = &inside[end..];
        rest = after.strip_prefix(')').unwrap_or(after);
        if out.len() > max_length {
            return None;
        }
    }
    if out.is_empty() && rest.len() == text.len() {
        return None;
    }
    out.push_str(rest);
    Some(out)
}

/// Where the parenthesis closes that was opened before `text`. As in browsers, one that is
/// missing is at the end of the value.
fn closing(text: &str) -> usize {
    let mut depth = 0;
    for (index, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' if depth == 0 => return index,
            ')' => depth -= 1,
            '<' | '>' => break,
            _ => {}
        }
    }
    let end = text.find(['"', '\'', ';', '}', '<', '>']);
    end.unwrap_or(text.len())
}

fn name_length(text: &str) -> usize {
    let end = text.find(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'));
    end.unwrap_or(text.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(text: &str, expected: &str) {
        assert_eq!(replaced(text.to_string()), expected);
    }

    #[test]
    fn a_variable_becomes_its_value() {
        check("fill=\"var(--a, #222)\"", "fill=\"#222\"");
        check("fill:var( --a ,rgb(1, 2, 3));x", "fill:rgb(1, 2, 3);x");
        check(
            "<style>:root{--a : red; --a-b:blue}.x{--a:lime;fill:var(--a);stroke:var(--a-b, black)}",
            "<style>:root{--a : red; --a-b:blue}.x{--a:lime;fill:red;stroke:blue}",
        );
        check(
            "<g style=\"--a:red\"><path fill=\"var(--a)\"/>",
            "<g style=\"--a:red\"><path fill=\"red\"/>",
        );
    }

    #[test]
    fn variables_can_be_inside_of_others() {
        check("var(--a, var(--b, #333))", "#333");
        check(
            "--b: var(--c); --c: red; var(--a, var(--b))",
            "--b: red; --c: red; red",
        );
        // One that refers to itself has no end.
        let endless = replaced("--a: var(--a); var(--a)".to_string());
        assert!(endless.ends_with("var(--a)"), "{endless}");
    }

    #[test]
    fn without_a_value_it_is_inherited() {
        check("fill=\"var(--a)\"", "fill=\"inherit\"");
        check("fill=\"var(--a,)\"", "fill=\"inherit\"");
    }

    #[test]
    fn a_missing_parenthesis_is_at_the_end_of_the_value() {
        check(
            "<a fill=\"var(--a, var(--b)\"/><b fill='var(--a, red)'/>",
            "<a fill=\"inherit\"/><b fill='red'/>",
        );
        check(
            "x{fill:var(--a, red;stroke:blue}",
            "x{fill:red;stroke:blue}",
        );
        check("var(--a", "inherit");
    }

    #[test]
    fn other_text_stays_as_it_is() {
        check("<!-- a -- b -->", "<!-- a -- b -->");
        check("no variables", "no variables");
    }

    #[test]
    fn values_cannot_fill_the_memory() {
        let mut text = String::from("--a0: 0123456789;");
        for level in 1..9 {
            let inner = format!("var(--a{}) ", level - 1).repeat(50);
            text += &format!("--a{level}: {inner};");
        }
        text += "var(--a8)";
        assert!(replaced(text).len() < 2 * MAX_GROWTH);
    }
}

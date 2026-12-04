//! Python `str` · `re \s` 공백 및 줄바꿈 규칙 복제.
//! Python 코어와 공존하는 동안 경계 문자(전각 공백, ASCII 제어 구분자 `\x1c`–`\x1f`, `\u{2028}` 등)에서 결과가 어긋나지 않게 맞춘다.

/// Python `str.isspace()` / `re` `\s`와 같은 공백 판정.
/// Rust `char::is_whitespace()`는 `\x1c`–`\x1f`를 포함하지 않으므로 명시적으로 더한다.
pub fn is_py_space(c: char) -> bool {
    c.is_whitespace() || ('\u{001c}'..='\u{001f}').contains(&c)
}

/// Python `str.strip()`
pub fn py_strip(s: &str) -> &str {
    s.trim_matches(is_py_space)
}

/// Python `str.split()` (연속 공백을 하나로 보고 빈 조각 제외)
pub fn py_split_ws(s: &str) -> Vec<&str> {
    s.split(is_py_space).filter(|part| !part.is_empty()).collect()
}

/// Python `" ".join(s.split())`
pub fn py_collapse_ws(s: &str) -> String {
    py_split_ws(s).join(" ")
}

/// Python `str.splitlines()` (끝 줄바꿈 뒤의 빈 조각을 넣지 않는다).
/// 경계: `\r\n`, `\n`, `\r`, `\x0b`, `\x0c`, `\x1c`, `\x1d`, `\x1e`, `\u{85}`, `\u{2028}`, `\u{2029}`.
pub fn py_splitlines(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut iter = s.char_indices().peekable();
    while let Some((idx, ch)) = iter.next() {
        let is_break = matches!(
            ch,
            '\n' | '\r'
                | '\x0b'
                | '\x0c'
                | '\x1c'
                | '\x1d'
                | '\x1e'
                | '\u{0085}'
                | '\u{2028}'
                | '\u{2029}'
        );
        if is_break {
            out.push(&s[start..idx]);
            if ch == '\r' && matches!(iter.peek(), Some(&(_, '\n'))) {
                iter.next();
                start = idx + 2;
                continue;
            }
            start = idx + ch.len_utf8();
        }
    }
    if start < s.len() {
        out.push(&s[start..]);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn space_matches_python_extra_controls() {
        for c in [' ', '\t', '\n', '\r', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\x1f', '\u{00a0}', '\u{3000}'] {
            assert!(is_py_space(c), "expected space: {c:?}");
        }
        assert!(!is_py_space('a'));
        assert!(!is_py_space('-'));
    }

    #[test]
    fn strip_and_collapse() {
        assert_eq!(py_strip("\u{3000}\u{00a0} WTO \x1f"), "WTO");
        assert_eq!(py_split_ws("  Project\u{3000}Atlas\t2  "), vec!["Project", "Atlas", "2"]);
        assert_eq!(py_collapse_ws("  Project\u{3000}Atlas\t2  "), "Project Atlas 2");
        assert_eq!(py_collapse_ws(" \x1c\u{00a0} "), "");
    }

    #[test]
    fn splitlines_matches_python() {
        assert_eq!(py_splitlines(""), Vec::<&str>::new());
        assert_eq!(py_splitlines("\n"), vec![""]);
        assert_eq!(py_splitlines("a\n\n"), vec!["a", ""]);
        assert_eq!(py_splitlines("a\r\nb\rc\nd"), vec!["a", "b", "c", "d"]);
        assert_eq!(py_splitlines("a\u{2028}b\u{2029}c\u{0085}d\x0be\x0cf\x1cg"), vec!["a", "b", "c", "d", "e", "f", "g"]);
        assert_eq!(py_splitlines("\u{feff}- WTO\n"), vec!["\u{feff}- WTO"]);
    }
}

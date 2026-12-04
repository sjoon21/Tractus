//! 한국어 숫자 표기 바꾸기(ITN): `src/tractus/itn.py`의 1:1 순수 Rust 이식.
//! 음성 인식이 한글로 적은 한자어 수를 숫자로 바꾼다 ("삼십 프로" → "30프로", "이천이십육 년" → "2026년").

const DIGITS: &[(&str, u64)] = &[
    ("영", 0),
    ("공", 0),
    ("일", 1),
    ("이", 2),
    ("삼", 3),
    ("사", 4),
    ("오", 5),
    ("육", 6),
    ("칠", 7),
    ("팔", 8),
    ("구", 9),
];

const SMALL: &[(&str, u64)] = &[("십", 10), ("백", 100), ("천", 1000)];
const BIG: &[(&str, u64)] = &[("만", 10_000), ("억", 100_000_000), ("조", 1_000_000_000_000)];

/// `itn.py`의 `UNITS`를 길이(글자 수) 내림차순으로 정렬한 목록.
const UNITS: &[&str] = &[
    "퍼센트", "바이트", "페이지", "포인트", "라운드",
    "개월", "년도", "시간", "주년", "주차", "번째", "차례", "회차", "프로", "킬로", "미터", "센티", "밀리", "그램", "리터", "기가", "메가", "테라", "인분", "군데", "종류", "단계", "년생", "학년", "학기", "분기", "시즌", "버전", "레벨",
    "달러", "위안", "유로",
    "원", "엔", "명", "개", "년", "월", "일", "시", "분", "초", "주", "번", "차", "회", "층", "대", "건", "배", "세", "살", "점", "%", "위", "등", "쪽", "장", "권", "호", "기", "톤", "평",
];

const ATTACHED_OK: &[&str] = &["년", "년도", "월", "개월", "프로", "퍼센트", "%", "층", "분기", "주년"];

const PARTICLE_START: &str = "이가을를은는에의도만로으와과부까나쯤씩째간짜밖마보처동입였라랑요인";

const NOT_UNIT: &[&str] = &["회의", "기간", "시도", "대로"];

fn digit_val(c: char) -> Option<u64> {
    let mut buf = [0u8; 4];
    let s = c.encode_utf8(&mut buf);
    DIGITS.iter().find_map(|&(k, v)| (k == s).then_some(v))
}

fn small_val(c: char) -> Option<u64> {
    let mut buf = [0u8; 4];
    let s = c.encode_utf8(&mut buf);
    SMALL.iter().find_map(|&(k, v)| (k == s).then_some(v))
}

fn big_val(c: char) -> Option<u64> {
    let mut buf = [0u8; 4];
    let s = c.encode_utf8(&mut buf);
    BIG.iter().find_map(|&(k, v)| (k == s).then_some(v))
}

fn is_num_char(c: char) -> bool {
    digit_val(c).is_some() || small_val(c).is_some() || big_val(c).is_some()
}

fn is_big_char(c: char) -> bool {
    matches!(c, '만' | '억' | '조')
}

fn is_hangul_syllable(c: char) -> bool {
    ('가'..='힣').contains(&c)
}

/// 한자어 수 → `[(만 미만 값, 큰 단위 글자 또는 '\0')]`. 수의 모양이 아니면 `None`.
pub fn parse(run: &str) -> Option<Vec<(u64, Option<char>)>> {
    let mut groups: Vec<(u64, Option<char>)> = Vec::new();
    let mut cur: u64 = 0;
    let mut digit: Option<u64> = None;
    let mut last_small: u64 = 10_000;
    let mut last_big: u64 = 10_000_000_000_000;

    for ch in run.chars() {
        if ch == ' ' {
            continue;
        }
        if let Some(d) = digit_val(ch) {
            if digit.is_some() {
                return None;
            }
            digit = Some(d);
        } else if let Some(sm) = small_val(ch) {
            if sm >= last_small || digit == Some(0) {
                return None;
            }
            cur += digit.unwrap_or(1) * sm;
            digit = None;
            last_small = sm;
        } else if let Some(bg) = big_val(ch) {
            let n = cur + digit.unwrap_or(0);
            if bg >= last_big || n == 0 {
                return None;
            }
            groups.push((n, Some(ch)));
            cur = 0;
            digit = None;
            last_small = 10_000;
            last_big = bg;
        } else {
            return None;
        }
    }

    let tail = cur + digit.unwrap_or(0);
    if tail != 0 || digit == Some(0) || groups.is_empty() {
        groups.push((tail, None));
    }
    Some(groups)
}

pub fn render(groups: &[(u64, Option<char>)]) -> String {
    groups
        .iter()
        .map(|&(n, big)| match big {
            Some(c) => format!("{n}{c}"),
            None => n.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text[pos..]`에서 `_RUN` 정규식과 동일하게 최장 매치를 찾는다.
/// 반환: `(run_end, space_str, unit_opt, match_end)` (모두 `text`의 바이트 오프셋).
fn match_run(text: &str, pos: usize) -> Option<(usize, bool, Option<&'static str>, usize)> {
    // lookbehind: `(?<![가-힣0-9])`
    if let Some(prev) = text[..pos].chars().next_back() {
        if is_hangul_syllable(prev) || prev.is_ascii_digit() {
            return None;
        }
    }
    let first = text[pos..].chars().next()?;
    if !is_num_char(first) {
        return None;
    }

    // Group 1: `(?:[_N]*[만억조] )*[_N]+` (탐욕 매치)
    let mut end = pos;
    loop {
        while let Some(c) = text[end..].chars().next() {
            if is_num_char(c) {
                end += c.len_utf8();
            } else {
                break;
            }
        }
        // 직전 글자가 만|억|조이고 바로 뒤가 " " + [_N] 이면 이어 붙인다.
        let ended_with_big = text[pos..end].chars().next_back().is_some_and(is_big_char);
        if ended_with_big && text[end..].starts_with(' ') {
            if let Some(next_after_space) = text[end + 1..].chars().next() {
                if is_num_char(next_after_space) {
                    end += 1;
                    continue;
                }
            }
        }
        break;
    }

    let mut cur = end;
    let has_space = text[cur..].starts_with(' ');
    if has_space {
        cur += 1;
    }
    let unit = UNITS.iter().copied().find(|&u| text[cur..].starts_with(u));
    if let Some(u) = unit {
        cur += u.len();
    }
    Some((end, has_space, unit, cur))
}

fn replace_match(text: &str, pos: usize, run_end: usize, has_space: bool, unit: Option<&'static str>, match_end: usize) -> String {
    let full = &text[pos..match_end];
    let run = &text[pos..run_end];
    let flat: String = run.chars().filter(|&c| c != ' ').collect();
    let flat_chars: Vec<char> = flat.chars().collect();
    let nxt = text[match_end..].chars().next();

    match unit {
        None => {
            let two_char_sip = flat_chars.len() == 2 && flat_chars[1] == '십';
            let three_plus_unit = flat_chars.len() >= 3
                && flat_chars.iter().any(|&c| small_val(c).is_some() || big_val(c).is_some());
            if !(three_plus_unit || two_char_sip) {
                return full.to_string();
            }
            if !has_space && nxt.is_some_and(is_hangul_syllable) {
                return full.to_string();
            }
        }
        Some(u) => {
            if let Some(nc) = nxt.filter(|&c| is_hangul_syllable(c)) {
                let mut pair = String::with_capacity(u.len() + nc.len_utf8());
                pair.push_str(u);
                pair.push(nc);
                if !PARTICLE_START.contains(nc) || NOT_UNIT.contains(&pair.as_str()) {
                    return full.to_string();
                }
            }
            if flat_chars.len() == 1 {
                let ch = flat_chars[0];
                if ch == '이' || is_big_char(ch) {
                    return full.to_string();
                }
                if !has_space && (small_val(ch).is_some() || !ATTACHED_OK.contains(&u)) {
                    return full.to_string();
                }
            }
        }
    }

    let Some(groups) = parse(run) else {
        return full.to_string();
    };
    let out = render(&groups);
    match unit {
        None => {
            if has_space {
                format!("{out} ")
            } else {
                out
            }
        }
        Some(u) => {
            let last_has_big = groups.last().is_some_and(|g| g.1.is_some());
            if last_has_big && has_space {
                format!("{out} {u}")
            } else {
                format!("{out}{u}")
            }
        }
    }
}

/// 음성 인식 결과 한 줄의 한자어 수를 숫자로. 한글이 없으면 그대로.
pub fn korean_numbers(text: &str) -> String {
    if !text.chars().any(is_hangul_syllable) {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut pos = 0usize;
    while pos < text.len() {
        if let Some((run_end, has_space, unit, match_end)) = match_run(text, pos) {
            out.push_str(&replace_match(text, pos, run_end, has_space, unit, match_end));
            pos = match_end;
        } else if let Some(ch) = text[pos..].chars().next() {
            out.push(ch);
            pos += ch.len_utf8();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_order_is_longest_first() {
        for w in UNITS.windows(2) {
            assert!(w[0].chars().count() >= w[1].chars().count(), "{:?}", w);
        }
    }

    #[test]
    fn parse_valid_and_invalid_shapes() {
        assert_eq!(parse("이천이십육"), Some(vec![(2026, None)]));
        assert_eq!(parse("삼억오천만"), Some(vec![(3, Some('억')), (5000, Some('만'))]));
        assert_eq!(parse("천백"), Some(vec![(1100, None)]));
        for bad in ["일이", "오일", "백천", "공조", "만억"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }
}

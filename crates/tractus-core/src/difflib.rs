//! CPython `difflib.SequenceMatcher` 1:1 이식 (`notes::derive_lines` · `align::remap_words` 전용).

use std::collections::HashMap;
use std::hash::Hash;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tag {
    Equal,
    Replace,
    Delete,
    Insert,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Opcode {
    pub tag: Tag,
    pub i1: usize,
    pub i2: usize,
    pub j1: usize,
    pub j2: usize,
}

pub struct SequenceMatcher<'a, T: Eq + Hash> {
    a: &'a [T],
    b: &'a [T],
    b2j: HashMap<&'a T, Vec<usize>>,
}

impl<'a, T: Eq + Hash> SequenceMatcher<'a, T> {
    pub fn new(a: &'a [T], b: &'a [T], autojunk: bool) -> Self {
        let mut b2j: HashMap<&'a T, Vec<usize>> = HashMap::new();
        for (i, elt) in b.iter().enumerate() {
            b2j.entry(elt).or_default().push(i);
        }
        if autojunk && b.len() >= 200 {
            let ntest = b.len() / 100 + 1;
            let popular: Vec<&'a T> = b2j
                .iter()
                .filter_map(|(&k, idxs)| (idxs.len() > ntest).then_some(k))
                .collect();
            for k in popular {
                b2j.remove(&k);
            }
        }
        Self { a, b, b2j }
    }

    pub fn find_longest_match(
        &self,
        alo: usize,
        ahi: usize,
        blo: usize,
        bhi: usize,
    ) -> (usize, usize, usize) {
        let mut besti = alo;
        let mut bestj = blo;
        let mut bestsize = 0usize;
        let mut j2len: HashMap<usize, usize> = HashMap::new();

        for i in alo..ahi {
            let mut newj2len: HashMap<usize, usize> = HashMap::new();
            if let Some(indices) = self.b2j.get(&self.a[i]) {
                for &j in indices {
                    if j < blo {
                        continue;
                    }
                    if j >= bhi {
                        break;
                    }
                    let k = j
                        .checked_sub(1)
                        .and_then(|prev| j2len.get(&prev).copied())
                        .unwrap_or(0)
                        + 1;
                    newj2len.insert(j, k);
                    if k > bestsize {
                        besti = i + 1 - k;
                        bestj = j + 1 - k;
                        bestsize = k;
                    }
                }
            }
            j2len = newj2len;
        }
        (besti, bestj, bestsize)
    }

    pub fn get_matching_blocks(&self) -> Vec<(usize, usize, usize)> {
        let mut queue = vec![(0usize, self.a.len(), 0usize, self.b.len())];
        let mut matching = Vec::new();
        while let Some((alo, ahi, blo, bhi)) = queue.pop() {
            let (i, j, k) = self.find_longest_match(alo, ahi, blo, bhi);
            if k > 0 {
                matching.push((i, j, k));
                if alo < i && blo < j {
                    queue.push((alo, i, blo, j));
                }
                if i + k < ahi && j + k < bhi {
                    queue.push((i + k, ahi, j + k, bhi));
                }
            }
        }
        matching.sort_unstable();

        let mut non_adjacent: Vec<(usize, usize, usize)> = Vec::with_capacity(matching.len() + 1);
        let (mut i1, mut j1, mut k1) = (0usize, 0usize, 0usize);
        for (i2, j2, k2) in matching {
            if i1 + k1 == i2 && j1 + k1 == j2 {
                k1 += k2;
            } else {
                if k1 > 0 {
                    non_adjacent.push((i1, j1, k1));
                }
                (i1, j1, k1) = (i2, j2, k2);
            }
        }
        if k1 > 0 {
            non_adjacent.push((i1, j1, k1));
        }
        non_adjacent.push((self.a.len(), self.b.len(), 0));
        non_adjacent
    }

    pub fn get_opcodes(&self) -> Vec<Opcode> {
        let mut out = Vec::new();
        let (mut i, mut j) = (0usize, 0usize);
        for (ai, bj, size) in self.get_matching_blocks() {
            let tag = if i < ai && j < bj {
                Some(Tag::Replace)
            } else if i < ai {
                Some(Tag::Delete)
            } else if j < bj {
                Some(Tag::Insert)
            } else {
                None
            };
            if let Some(tag) = tag {
                out.push(Opcode {
                    tag,
                    i1: i,
                    i2: ai,
                    j1: j,
                    j2: bj,
                });
            }
            i = ai + size;
            j = bj + size;
            if size > 0 {
                out.push(Opcode {
                    tag: Tag::Equal,
                    i1: ai,
                    i2: i,
                    j1: bj,
                    j2: j,
                });
            }
        }
        out
    }

    pub fn ratio(&self) -> f64 {
        let total = self.a.len() + self.b.len();
        if total == 0 {
            return 1.0;
        }
        let matches: usize = self
            .get_matching_blocks()
            .into_iter()
            .map(|(_, _, size)| size)
            .sum();
        (2.0 * matches as f64) / (total as f64)
    }
}

pub fn char_ratio(a: &str, b: &str, autojunk: bool) -> f64 {
    let av: Vec<char> = a.chars().collect();
    let bv: Vec<char> = b.chars().collect();
    SequenceMatcher::new(&av, &bv, autojunk).ratio()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequence_matcher_opcodes_and_ratio() {
        let a = ["하나", "둘", "셋", "넷"];
        let b = ["하나", "셋", "다섯", "넷"];
        let ops = SequenceMatcher::new(&a, &b, false).get_opcodes();
        assert_eq!(
            ops,
            vec![
                Opcode { tag: Tag::Equal, i1: 0, i2: 1, j1: 0, j2: 1 },
                Opcode { tag: Tag::Delete, i1: 1, i2: 2, j1: 1, j2: 1 },
                Opcode { tag: Tag::Equal, i1: 2, i2: 3, j1: 1, j2: 2 },
                Opcode { tag: Tag::Insert, i1: 3, i2: 3, j1: 2, j2: 3 },
                Opcode { tag: Tag::Equal, i1: 3, i2: 4, j1: 3, j2: 4 },
            ]
        );
        let r = char_ratio("오늘은 예산을 검토합니다", "오늘은 예산안을 검토합니다", true);
        assert!((r - 26.0 / 27.0).abs() < 1e-12);
    }
}

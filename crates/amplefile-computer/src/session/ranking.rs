#[derive(Clone, Copy)]
pub(super) struct Match {
    pub(super) score: u16,
    pub(super) reason: &'static str,
}

fn normalized(value: &str, limit: usize) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .chars()
        .take(limit)
        .collect()
}

fn words(value: &str) -> impl Iterator<Item = &str> {
    value
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .filter(|s| !s.is_empty())
}

fn distance(a: &[char], b: &[char]) -> usize {
    let mut earlier = vec![0; b.len() + 1];
    let mut previous: Vec<_> = (0..=b.len()).collect();
    let mut current = vec![0; b.len() + 1];
    for (i, &ch) in a.iter().enumerate() {
        current[0] = i + 1;
        for (j, &other) in b.iter().enumerate() {
            let n = j + 1;
            let cost = usize::from(ch != other);
            current[n] = (previous[n] + 1)
                .min(current[j] + 1)
                .min(previous[j] + cost);
            if i > 0 && j > 0 && ch == b[j - 1] && a[i - 1] == other {
                current[n] = current[n].min(earlier[j - 1] + 1);
            }
        }
        std::mem::swap(&mut earlier, &mut previous);
        std::mem::swap(&mut previous, &mut current);
    }
    previous[b.len()]
}

pub(super) fn ranked_match(values: &[&str], text: &str) -> Option<Match> {
    let query = normalized(text, 256);
    if query.is_empty() {
        return None;
    }
    let candidates = values
        .iter()
        .filter(|s| !s.is_empty())
        .map(|value| normalized(value, 512))
        .collect::<Vec<_>>();
    let (score, reason) = if candidates.contains(&query) {
        (1000, "exact")
    } else if candidates
        .iter()
        .any(|s| s.starts_with(&query) || words(s).any(|word| word.starts_with(&query)))
    {
        (950, "prefix")
    } else if candidates.iter().any(|s| s.contains(&query)) {
        (900, "substring")
    } else {
        let query: Vec<_> = query.chars().collect();
        let mut best = 0;
        for candidate in candidates
            .iter()
            .flat_map(|s| std::iter::once(s.as_str()).chain(words(s)))
        {
            if candidate.is_empty() {
                continue;
            }
            let chars: Vec<_> = candidate.chars().take(257).collect();
            let longer = query.len().max(chars.len());
            if chars.len() > 256 || query.len().abs_diff(chars.len()) * 100 > longer * 28 {
                continue;
            }
            let similar = (longer - distance(&query, &chars)) * 1000 / longer;
            best = best.max(similar);
        }
        if best < 720 {
            return None;
        }
        (best as u16, "fuzzy")
    };
    Some(Match { score, reason })
}

//! Ported from Scrappyoff/VIctory-LowEnd (GPL-3.0), measured there on a Ryzen 5 3600 +
//! 16 GB: +1.7 fps from fewer full-detail NPCs and shorter draw distances.
//!
//! The title's data files changed as they are read (`VICTORY_DATA_PATCH=<file>`): the
//! archives' payloads are zlib streams that DirectStorage requests hand to this layer to
//! inflate, so the text of an XML setting can be replaced in the inflated bytes before the
//! title parses them, and the files on disk stay as they are. Each line of the file is
//! `<from> => <to>`, optionally followed by ` @ <context>`: every `<from>` in a piece that
//! also holds `<context>` becomes `<to>`. `<from>` and `<to>` are the same length (a piece
//! is a fixed 64 KiB of a file, so nothing may move); a line that is not is skipped with a
//! warning. `#` starts a comment.
//!
//! A line `<name> *= <factor>` scales the time-of-day lists of the timecycle files instead:
//! every number of `<name> 1.0000 1.0000 ...` (the tag, a space, then the values up to the
//! next `<`) is multiplied by `<factor>` and written back in the same width. The weather
//! modifiers (`<name>0.5 0.0`, no space) are left alone. `<name> := <value>` sets every
//! number of those lists to `<value>` instead.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug)]
struct Rule {
    from: Vec<u8>,
    to: Vec<u8>,
    context: Vec<u8>,
    /// A `*=` (false) or `:=` (true) line: `from` is `<name> ` and the values after it are
    /// multiplied by, or set to, the number.
    scale: Option<(bool, f64)>,
    hits: AtomicU64,
}

fn parse(text: &str) -> Vec<Rule> {
    let mut rules = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim_end_matches('\r');
        if line.trim_start().starts_with('#') || line.trim().is_empty() {
            continue;
        }
        let (body, context) = match line.rsplit_once(" @ ") {
            Some((b, c)) => (b, c.trim()),
            None => (line, ""),
        };
        let list = body.split_once(" *= ").map(|(n, f)| (n, f, false)).or_else(|| body.split_once(" := ").map(|(n, f)| (n, f, true)));
        if let Some((name, factor, set)) = list {
            let name = name.trim().trim_start_matches('<').trim_end_matches('>');
            match factor.trim().parse::<f64>() {
                Ok(f) if !name.is_empty() => rules.push(Rule {
                    from: format!("<{name}> ").into(),
                    to: Vec::new(),
                    context: context.into(),
                    scale: Some((set, f)),
                    hits: AtomicU64::new(0),
                }),
                _ => tracing::warn!(line = n + 1, "datapatch: a '*=' or ':=' line without a name or a number skipped"),
            }
            continue;
        }
        let Some((from, to)) = body.split_once(" => ") else {
            tracing::warn!(line = n + 1, "datapatch: a line without ' => ' skipped");
            continue;
        };
        let (from, to) = (from.trim_start(), to.trim_end());
        if from.is_empty() || from.len() != to.len() {
            tracing::warn!(line = n + 1, from, to, "datapatch: <from> and <to> differ in length; line skipped");
            continue;
        }
        rules.push(Rule { from: from.into(), to: to.into(), context: context.into(), scale: None, hits: AtomicU64::new(0) });
    }
    rules
}

fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    let first = *needle.first()?;
    let mut at = from;
    while at + needle.len() <= hay.len() {
        let i = at + hay[at..hay.len() - needle.len() + 1].iter().position(|&b| b == first)?;
        if hay[i..i + needle.len()] == *needle {
            return Some(i);
        }
        at = i + 1;
    }
    None
}

fn rules() -> &'static [Rule] {
    static RULES: OnceLock<Vec<Rule>> = OnceLock::new();
    RULES.get_or_init(|| {
        let Some(path) = std::env::var_os("VICTORY_DATA_PATCH") else { return Vec::new() };
        let rules = parse(&std::fs::read_to_string(&path).unwrap_or_default());
        tracing::info!(file = %std::path::Path::new(&path).display(), rules = rules.len(), "datapatch: the title's data files are changed as they are read (VICTORY_DATA_PATCH)");
        rules
    })
}

/// Multiplies each number of a space-separated list in place, keeping each one's width
/// and decimals (`1.0000` by 0.6 is `0.6000`); one that would not fit is left alone.
fn scale_numbers(list: &mut [u8], factor: f64, set: bool) {
    let mut i = 0;
    while i < list.len() {
        if list[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        while i < list.len() && !list[i].is_ascii_whitespace() {
            i += 1;
        }
        let word = &list[start..i];
        let Some(value) = std::str::from_utf8(word).ok().and_then(|w| w.parse::<f64>().ok()) else { continue };
        let decimals = word.iter().position(|&b| b == b'.').map_or(0, |d| word.len() - d - 1);
        let text = format!("{:.*}", decimals, if set { factor } else { value * factor });
        if text.len() <= word.len() {
            let pad = word.len() - text.len();
            list[start..start + pad].fill(b' ');
            list[start + pad..i].copy_from_slice(text.as_bytes());
        }
    }
}

fn apply_rules(rules: &[Rule], out: &mut [u8]) -> u64 {
    let mut changed = 0;
    for rule in rules {
        if !rule.context.is_empty() && find(out, &rule.context, 0).is_none() {
            continue;
        }
        let mut at = 0;
        while let Some(i) = find(out, &rule.from, at) {
            if let Some((set, number)) = rule.scale {
                let start = i + rule.from.len();
                let end = out[start..].iter().position(|&b| b == b'<').map_or(out.len(), |p| start + p);
                scale_numbers(&mut out[start..end], number, set);
                at = end;
            } else {
                out[i..i + rule.to.len()].copy_from_slice(&rule.to);
                at = i + rule.to.len();
            }
            changed += 1;
            let n = rule.hits.fetch_add(1, Ordering::Relaxed) + 1;
            if n.is_power_of_two() {
                tracing::info!(from = %String::from_utf8_lossy(&rule.from), to = %String::from_utf8_lossy(&rule.to), n, "datapatch: a setting replaced");
            }
        }
    }
    changed
}

/// `VICTORY_DATA_DUMP=<folder>`: every text piece (and `PSIN` metadata piece) the title
/// loads is written there once, named by its content's hash, so the settings it really
/// reads can be looked through.
fn dump_dir() -> Option<&'static std::path::Path> {
    static DIR: OnceLock<Option<std::path::PathBuf>> = OnceLock::new();
    DIR.get_or_init(|| {
        let dir = std::path::PathBuf::from(std::env::var_os("VICTORY_DATA_DUMP")?);
        let _ = std::fs::create_dir_all(&dir);
        tracing::info!(dir = %dir.display(), "datapatch: the title's text data is written out as it loads (VICTORY_DATA_DUMP)");
        Some(dir)
    })
    .as_deref()
}

fn dump(dir: &std::path::Path, piece: &[u8], text: bool) {
    let hash = piece.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    let path = dir.join(format!("{hash:016x}.{}", if text { "xml" } else { "psin" }));
    if !path.exists() {
        let _ = std::fs::write(path, piece);
    }
}

/// Changes a piece the title is about to read, if it is text that a rule names.
pub(crate) fn apply(out: &mut [u8]) {
    let rules = rules();
    let dir = dump_dir();
    if (rules.is_empty() && dir.is_none()) || out.len() < 16 {
        return;
    }
    // Text only: binary resources (most pieces) are left alone after a glance.
    let head = &out[..out.len().min(256)];
    let text = head.iter().filter(|&&b| b == 0).count() <= 4;
    if let Some(dir) = dir
        && (text || out.starts_with(b"PSIN"))
    {
        dump(dir, out, text);
    }
    if text {
        apply_rules(rules, out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_rules_and_pieces() {
        let rules = parse("# x\n<A value=\"1.0\" => <A value=\"0.0\"\nbad line\n<B>5</B> => <B>0</B> @ <Pop>\nab => abc\n");
        assert_eq!(rules.len(), 2);
        assert_eq!(rules[1].context, b"<Pop>");
        let mut piece = b"<Pop><A value=\"1.0\"/><B>5</B><A value=\"1.0\"/></Pop>".to_vec();
        assert_eq!(apply_rules(&rules, &mut piece), 3);
        assert_eq!(piece, b"<Pop><A value=\"0.0\"/><B>0</B><A value=\"0.0\"/></Pop>");
        let mut other = b"<Q><B>5</B></Q>".to_vec();
        assert_eq!(apply_rules(&rules, &mut other), 0);
        let scale = parse("lod_mult_hd *= 0.6\n<reflection_lod_range_end> *= 0.4\n");
        let mut keys = b"<lod_mult_hd> 1.0000 0.5000 1.0000</lod_mult_hd><lod_mult_hd>0.500000 0.000000</lod_mult_hd><reflection_lod_range_end> 50.0000 x</reflection_lod_range_end>".to_vec();
        apply_rules(&scale, &mut keys);
        assert_eq!(
            keys,
            b"<lod_mult_hd> 0.6000 0.3000 0.6000</lod_mult_hd><lod_mult_hd>0.500000 0.000000</lod_mult_hd><reflection_lod_range_end> 20.0000 x</reflection_lod_range_end>".to_vec()
        );
        let set = parse("q := 2\n");
        let mut q = b"<q> 0.0000 0.0000</q>".to_vec();
        apply_rules(&set, &mut q);
        assert_eq!(q, b"<q> 2.0000 2.0000</q>".to_vec());
        assert_eq!(find(b"aab", b"ab", 0), Some(1));
        assert_eq!(find(b"ab", b"abc", 0), None);
    }
}

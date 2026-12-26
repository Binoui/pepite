use super::gameplay::{Evidence, Track};
use crate::core::time_util::parse_wow_head;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::time::UNIX_EPOCH;

const MINE: u32 = 0x1;
const PARTY: u32 = 0x2;
const RAID: u32 = 0x4;
const HOSTILE: u32 = 0x40;
const PLAYER: u32 = 0x400;
const SELF: u32 = MINE | PLAYER;
const GROUP_GAP: f64 = 300.0;

pub fn kind_of(inst: &str, name: &str) -> &'static str {
    const BGS: &[&str] = &[
        "Alterac Valley",
        "Warsong Gulch",
        "Arathi Basin",
        "Eye of the Storm",
        "Strand of the Ancients",
        "Isle of Conquest",
        "Darkspear Islands",
    ];
    const ARENAS: &[&str] = &["Ruins of Lordaeron", "The Ring of Valor", "Dalaran Sewers", "Tol'viron Arena"];
    if BGS.contains(&name) {
        return "bg";
    }
    if ARENAS.contains(&name) || name.contains("Arena") {
        return "arena";
    }
    if matches!(inst, "0" | "1") { "world" } else { "instance" }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    pub at: f64,
    pub kind: String,
    pub who: Option<String>,
    pub spell: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fight {
    pub start: f64,
    pub end: Option<f64>,
    pub boss: String,
    pub ok: Option<bool>,
    pub encounter_id: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct FileId {
    dev: u64,
    ino: u64,
    size: u64,
    mtime_ns: u128,
}

fn file_id(meta: &fs::Metadata) -> FileId {
    let mtime_ns =
        meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    #[cfg(unix)]
    let (dev, ino) = {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino())
    };
    #[cfg(not(unix))]
    let (dev, ino) = (0, 0);
    FileId { dev, ino, size: meta.len(), mtime_ns }
}

fn parse_flags(b: &[u8]) -> u32 {
    let s = std::str::from_utf8(b).unwrap_or("").trim();
    let s = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")).unwrap_or(s);
    u32::from_str_radix(s, 16).unwrap_or(0)
}

fn strip_quotes(b: &[u8]) -> String {
    let mut s = b;
    while s.first() == Some(&b'"') {
        s = &s[1..];
    }
    while s.last() == Some(&b'"') {
        s = &s[..s.len() - 1];
    }
    String::from_utf8_lossy(s).into_owned()
}

fn short_name(b: &[u8]) -> String {
    let full = strip_quotes(b);
    full.split('-').next().unwrap_or(&full).to_owned()
}

fn is_damage_ev(ev: &[u8]) -> bool {
    matches!(
        ev,
        b"SPELL_DAMAGE"
            | b"SPELL_PERIODIC_DAMAGE"
            | b"SWING_DAMAGE"
            | b"RANGE_DAMAGE"
            | b"ENVIRONMENTAL_DAMAGE"
    )
}

fn is_heal_ev(ev: &[u8]) -> bool {
    matches!(ev, b"SPELL_HEAL" | b"SPELL_PERIODIC_HEAL")
}

pub struct Log {
    pub path: Option<PathBuf>,
    pos: u64,
    stat: Option<FileId>,
    last_line: Vec<u8>,
    line_num: usize,
    track: Track,
    pub moments: Vec<Moment>,
    pub crits: Vec<(f64, i64, String)>,
    pub out: HashMap<i64, i64>,
    pub inc: HashMap<i64, i64>,
    pub zones: Vec<(f64, String, String)>,
    pub breaks: Vec<(f64, f64)>,
    pub fights: Vec<Fight>,
    pub seen: HashMap<(String, String), Vec<(f64, f64)>>,
    pub last_at: f64,
    head: Vec<u8>,
    base: f64,
    kb: HashMap<Vec<u8>, f64>,
}

impl Log {
    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            path,
            pos: 0,
            stat: None,
            last_line: Vec::new(),
            line_num: 0,
            track: Track::default(),
            moments: Vec::new(),
            crits: Vec::new(),
            out: HashMap::new(),
            inc: HashMap::new(),
            zones: Vec::new(),
            breaks: Vec::new(),
            fights: Vec::new(),
            seen: HashMap::new(),
            last_at: 0.0,
            head: Vec::new(),
            base: 0.0,
            kb: HashMap::new(),
        }
    }

    pub fn evidence(&self) -> &Evidence {
        &self.track.evidence
    }

    pub(super) fn take_evidence(&mut self) -> Evidence {
        std::mem::take(&mut self.track.evidence)
    }

    fn reset(&mut self) {
        let path = self.path.clone();
        *self = Self::new(path);
    }

    pub fn update(&mut self) {
        let Some(path) = self.path.clone() else { return };
        let Ok(meta) = fs::metadata(&path) else {
            self.reset();
            return;
        };
        let current = file_id(&meta);
        if let Some(prev) = self.stat {
            let same = prev.dev == current.dev && prev.ino == current.ino;
            if same && current.size == prev.size && current.mtime_ns == prev.mtime_ns {
                return;
            }
            if !same || current.size <= prev.size {
                self.reset();
            }
        }
        let Ok(mut f) = File::open(&path) else {
            self.reset();
            return;
        };
        if !self.last_line.is_empty() {
            let check_pos = self.pos.saturating_sub(self.last_line.len() as u64);
            let mut buf = vec![0u8; self.last_line.len()];
            let matched = f.seek(SeekFrom::Start(check_pos)).is_ok()
                && f.read_exact(&mut buf).is_ok()
                && buf == self.last_line;
            if !matched {
                self.reset();
                if f.seek(SeekFrom::Start(0)).is_err() {
                    return;
                }
            }
        }
        let mut reader = BufReader::new(f);
        let mut buf = Vec::new();
        while self.pos < current.size {
            buf.clear();
            let remaining = (current.size - self.pos) as usize;
            let Ok(n) = (&mut reader).take(remaining as u64).read_until(b'\n', &mut buf) else {
                self.reset();
                return;
            };
            if n == 0 || !buf.ends_with(b"\n") {
                break;
            }
            self.pos += n as u64;
            self.feed(&buf);
            std::mem::swap(&mut self.last_line, &mut buf);
        }
        if fs::metadata(&path).is_ok_and(|m| {
            let after = file_id(&m);
            after.dev == current.dev && after.ino == current.ino
        }) {
            self.stat = Some(current);
        } else {
            self.reset();
        }
    }

    pub fn feed(&mut self, line: &[u8]) {
        self.line_num += 1;
        let _ = self.feed_inner(line);
    }

    fn parse_at(&mut self, stamp: &[u8]) -> Option<f64> {
        let dot = stamp.iter().rposition(|&b| b == b'.')?;
        let head = &stamp[..dot];
        let frac = &stamp[dot + 1..];
        if dot == 0 || frac.is_empty() || frac.len() > 9 || !frac.iter().all(u8::is_ascii_digit) {
            return None;
        }
        if head != self.head.as_slice() {
            let head_str = std::str::from_utf8(head).ok()?;
            self.base = parse_wow_head(head_str, self.path.is_none())?;
            self.head.clear();
            self.head.extend_from_slice(head);
        }
        let frac_num: u64 = std::str::from_utf8(frac).ok()?.parse().ok()?;
        let denom = 10_f64.powi(frac.len() as i32);
        Some(self.base + frac_num as f64 / denom)
    }

    fn see(&mut self, name: &[u8], flags: u32, at: f64) {
        let short = short_name(name);
        let role = if flags & PARTY != 0 { "party" } else { "raid" };
        let intervals = self.seen.entry((short, role.into())).or_default();
        if let Some(last) = intervals.last_mut()
            && at - last.1 <= GROUP_GAP
        {
            last.1 = at;
        } else {
            intervals.push((at, at));
        }
    }

    fn feed_inner(&mut self, line: &[u8]) -> Option<()> {
        let trimmed = trim_end_crlf(line);
        let sep = trimmed.windows(2).position(|w| w == b"  ")?;
        let stamp = &trimmed[..sep];
        let body = &trimmed[sep + 2..];
        if body.is_empty() {
            return None;
        }
        let at = self.parse_at(stamp)?;
        let f: Vec<&[u8]> = body.splitn(10, |&b| b == b',').collect();
        let ev = f[0];
        if ev == b"COMBAT_LOG_VERSION" {
            if self.last_at != 0.0 {
                self.breaks.push((self.last_at, at));
                self.track.close(self.last_at);
            }
            self.track.advanced =
                f.len() >= 4 && f[1] == b"22" && f[2] == b"ADVANCED_LOG_ENABLED" && f[3] == b"1";
            self.last_at = at;
            return Some(());
        }
        self.last_at = at;
        if ev == b"ZONE_CHANGE" {
            if f.len() < 3 {
                return None;
            }
            let name = strip_quotes(f[2]);
            if name != "UNKNOWN AREA" {
                let inst = std::str::from_utf8(f[1]).ok()?.to_owned();
                if self.zones.last().is_some_and(|z| z.1 != inst) {
                    self.track.close(at);
                }
                self.zones.push((at, inst, name));
            }
            return Some(());
        }
        if ev == b"ENCOUNTER_START" {
            if f.len() < 3 {
                return None;
            }
            self.fights.push(Fight {
                start: at,
                end: None,
                boss: strip_quotes(f[2]),
                ok: None,
                encounter_id: String::from_utf8_lossy(f[1]).into_owned(),
            });
            return Some(());
        }
        if ev == b"ENCOUNTER_END" {
            if f.len() < 6 {
                return None;
            }
            let enc_id = String::from_utf8_lossy(f[1]);
            for fi in self.fights.iter_mut().rev() {
                if fi.encounter_id == enc_id && fi.end.is_none() {
                    fi.end = Some(at);
                    fi.ok = Some(trim_ascii(f[5]) == b"1");
                    if fi.ok == Some(true) {
                        self.moments.push(Moment {
                            at,
                            kind: "boss".into(),
                            who: Some(fi.boss.clone()),
                            spell: None,
                        });
                    }
                    break;
                }
            }
            return Some(());
        }
        if f.len() < 9 {
            return None;
        }
        let sf = parse_flags(f[3]);
        let df = parse_flags(f[7]);
        let mine = (sf & SELF) == SELF && f[1].starts_with(b"Player-");
        if mine || ((df & SELF) == SELF && f[5].starts_with(b"Player-")) {
            self.track.feed(at, self.line_num, body, mine);
        }
        if self.path.is_some() {
            for (name, fl) in [(f[2], sf), (f[6], df)] {
                if fl & PLAYER != 0 && fl & (PARTY | RAID) != 0 && fl & MINE == 0 && name != b"nil" {
                    self.see(name, fl, at);
                }
            }
        }
        if is_damage_ev(ev) || is_heal_ev(ev) {
            let mine_out = sf & MINE != 0;
            let mine_in = df & MINE != 0 && df & PLAYER != 0 && is_damage_ev(ev);
            if !mine_out && !mine_in {
                return Some(());
            }
            let mut full: Vec<&[u8]> = body.split(|&b| b == b',').collect();
            if full.last().is_some_and(|&x| x == b"ST" || x == b"AOE") {
                full.pop();
            }
            let sec = at.floor() as i64;
            if is_heal_ev(ev) {
                if mine_out && full.len() >= 5 {
                    let amt: i64 = std::str::from_utf8(full[full.len() - 5]).ok()?.parse().ok()?;
                    let over: i64 = std::str::from_utf8(full[full.len() - 3]).ok()?.parse().ok()?;
                    *self.out.entry(sec).or_insert(0) += (amt - over).max(0);
                }
                return Some(());
            }
            if full.len() < 10 {
                return None;
            }
            let amount: i64 = std::str::from_utf8(full[full.len() - 10]).ok()?.parse().ok()?;
            if amount < 0 {
                return None;
            }
            if mine_out {
                *self.out.entry(sec).or_insert(0) += amount;
                if sf & PLAYER != 0 && full[full.len() - 3] == b"1" && amount > 0 {
                    let spell = if ev != b"SWING_DAMAGE" && full.len() > 10 {
                        strip_quotes(full[10])
                    } else {
                        "Melee".into()
                    };
                    self.crits.push((at, amount, spell));
                }
            }
            if mine_in {
                *self.inc.entry(sec).or_insert(0) += amount;
            }
            return Some(());
        }
        if ev == b"PARTY_KILL" && sf & MINE != 0 && sf & PLAYER != 0 {
            if f[5].starts_with(b"Player-") {
                self.kb.insert(f[5].to_vec(), at);
                self.moments.push(Moment {
                    at,
                    kind: "kill".into(),
                    who: Some(short_name(f[6])),
                    spell: None,
                });
            } else {
                self.moments.push(Moment {
                    at,
                    kind: "mob".into(),
                    who: Some(strip_quotes(f[6])),
                    spell: None,
                });
            }
            return Some(());
        }
        if ev == b"UNIT_DIED" && f.get(9).is_none_or(|&x| trim_ascii(x) != b"1") {
            if df & MINE != 0 && df & PLAYER != 0 {
                self.moments.push(Moment { at, kind: "death".into(), who: None, spell: None });
            } else if df & HOSTILE != 0
                && df & PLAYER != 0
                && at - self.kb.get(f[5]).copied().unwrap_or(-99.0) > 2.0
            {
                self.moments.push(Moment { at, kind: "hk".into(), who: Some(short_name(f[6])), spell: None });
            }
            return Some(());
        }
        if ev == b"SPELL_INTERRUPT" && sf & MINE != 0 {
            let full: Vec<&[u8]> = body.split(|&b| b == b',').collect();
            if full.len() >= 2 {
                self.moments.push(Moment {
                    at,
                    kind: "interrupt".into(),
                    who: Some(short_name(f[6])),
                    spell: Some(strip_quotes(full[full.len() - 2])),
                });
            }
        }
        Some(())
    }
}

fn trim_end_crlf(mut b: &[u8]) -> &[u8] {
    while matches!(b.last(), Some(b'\r' | b'\n')) {
        b = &b[..b.len() - 1];
    }
    b
}

fn trim_ascii(mut b: &[u8]) -> &[u8] {
    while b.first().is_some_and(u8::is_ascii_whitespace) {
        b = &b[1..];
    }
    while b.last().is_some_and(u8::is_ascii_whitespace) {
        b = &b[..b.len() - 1];
    }
    b
}

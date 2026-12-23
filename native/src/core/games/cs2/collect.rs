use super::timeline::bomb_text;
use crate::core::{
    config::Config,
    time_util::{format_now_local_iso_secs, now_epoch, round_n},
};
use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use serde_json::{Map as JsonMap, Value, json};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc, LazyLock,
    atomic::{AtomicBool, Ordering},
};
use std::thread::{self, JoinHandle};
use std::time::Duration;
use uuid::Uuid;

pub const APP_ID: i64 = 730;
const COMPONENTS: &[&str] =
    &["provider", "map", "round", "player_id", "player_state", "player_weapons", "player_match_stats"];
const MAX_BODY: usize = 1 << 20;
const MAX_MOMENTS_PER_POST: usize = 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(2);

const CFG_NAME: &str = "gamestate_integration_pepite.cfg";
const CS2_FOLDER: &str = "Counter-Strike Global Offensive";
#[cfg(target_os = "macos")]
const STEAM_ROOTS: &[&str] = &["Library/Application Support/Steam"];

#[cfg(target_os = "windows")]
const STEAM_ROOTS: &[&str] = &[r"C:\Program Files (x86)\Steam", r"C:\Program Files\Steam"];

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
const STEAM_ROOTS: &[&str] =
    &[".local/share/Steam", ".steam/steam", ".var/app/com.valvesoftware.Steam/.local/share/Steam"];

static VDF_TOKEN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#""((?:[^"\\]|\\.)*)"|//[^\n]*|([{}])|([^\s"{}]+)"#).unwrap());

fn log_line(text: &str) {
    let ts = format_now_local_iso_secs();
    let clock = ts.get(11..19).unwrap_or(&ts);
    let safe: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    println!("{clock} {safe}");
}

#[derive(Debug, Clone)]
pub struct Refused {
    pub status: u16,
    pub reason: String,
}

impl Refused {
    fn new(status: u16, reason: impl Into<String>) -> Self {
        Self { status, reason: reason.into() }
    }
}

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HTTP {}: {}", self.status, self.reason)
    }
}

impl std::error::Error for Refused {}

#[derive(Clone, Debug, PartialEq)]
pub struct MapSnap {
    pub name: String,
    pub phase: Option<String>,
    pub round: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Counts {
    pub kills: i64,
    pub deaths: i64,
    pub hs: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Me {
    pub team: Option<String>,
    pub counts: Option<Counts>,
    pub weapon: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Payload {
    pub map: Option<MapSnap>,
    pub round: Option<String>,
    pub win_team: Option<String>,
    pub bomb: Option<String>,
    pub bomb_changed: Option<bool>,
    pub me: Option<Me>,
    pub full: bool,
    pub prev_map_phase: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RoundState {
    pub number: i64,
    pub phase: String,
    pub team: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct OnMap {
    pub name: String,
    pub phase: Option<String>,
    pub completed: Option<i64>,
    pub had_live: bool,
    pub round: Option<RoundState>,
    pub bomb: Option<String>,
    pub counts: Option<Counts>,
}

pub type State = Option<OnMap>;

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

fn valid_token(token: &str) -> bool {
    let len = token.len();
    (16..=128).contains(&len) && token.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

fn obj<'a>(d: &'a JsonMap<String, Value>, key: &str) -> Option<&'a JsonMap<String, Value>> {
    d.get(key).and_then(Value::as_object)
}

fn clean_text(v: Option<&Value>) -> Option<String> {
    let s = v?.as_str()?;
    let len = s.chars().count();
    if !(1..=256).contains(&len) || s.chars().any(char::is_control) {
        return None;
    }
    Some(s.to_owned())
}

fn clean_count(v: Option<&Value>) -> Option<i64> {
    let val = v?;
    if val.is_boolean() {
        return None;
    }
    val.as_i64().filter(|&n| n >= 0)
}

fn active_weapon(weapons: &JsonMap<String, Value>) -> Option<String> {
    let mut reloading = None;
    for val in weapons.values() {
        let Some(w) = val.as_object() else { continue };
        let state = w.get("state").and_then(Value::as_str);
        let Some(name) = clean_text(w.get("name")) else { continue };
        if state == Some("active") {
            return Some(name);
        }
        if state == Some("reloading") && reloading.is_none() {
            reloading = Some(name);
        }
    }
    reloading
}

pub fn check(body: &[u8], token: &str) -> std::result::Result<Payload, Refused> {
    let val: Value = serde_json::from_slice(body).map_err(|_| Refused::new(400, "not JSON"))?;
    let doc = val.as_object().ok_or_else(|| Refused::new(400, "not a JSON object"))?;

    let sent = obj(doc, "auth").and_then(|a| a.get("token")).and_then(Value::as_str);
    if !sent.is_some_and(|s| constant_time_eq(s.as_bytes(), token.as_bytes())) {
        return Err(Refused::new(401, "wrong auth token"));
    }

    let provider = obj(doc, "provider");
    let appid = provider.and_then(|p| p.get("appid")).filter(|v| !v.is_boolean()).and_then(Value::as_i64);
    if appid != Some(APP_ID) {
        return Err(Refused::new(403, "not Counter-Strike 2"));
    }

    let m = obj(doc, "map");
    let r = obj(doc, "round");
    let pl = obj(doc, "player");

    let map_snap = m.and_then(|m| {
        let name = clean_text(m.get("name"))?;
        Some(MapSnap { name, phase: clean_text(m.get("phase")), round: clean_count(m.get("round")) })
    });

    let sid = provider.and_then(|p| p.get("steamid")).and_then(Value::as_str).filter(|s| !s.is_empty());
    let me = if let (Some(sid), Some(pl)) = (sid, pl)
        && pl.get("steamid").and_then(Value::as_str) == Some(sid)
    {
        let st = obj(pl, "state");
        let ms = obj(pl, "match_stats");
        let kills = ms.and_then(|x| clean_count(x.get("kills")));
        let deaths = ms.and_then(|x| clean_count(x.get("deaths")));
        let hs = st.and_then(|x| clean_count(x.get("round_killhs")));
        let counts = match (kills, deaths) {
            (Some(k), Some(d)) => Some(Counts { kills: k, deaths: d, hs }),
            _ => None,
        };
        let team =
            pl.get("team").and_then(Value::as_str).filter(|t| matches!(*t, "CT" | "T")).map(str::to_owned);
        let weapon = obj(pl, "weapons").and_then(active_weapon);
        Some(Me { team, counts, weapon })
    } else {
        None
    };

    let prev = obj(doc, "previously");
    let added = obj(doc, "added");
    let bomb = r.and_then(|x| clean_text(x.get("bomb")));
    let bomb_changed = if prev.is_some() || added.is_some() {
        let prev_round = prev.and_then(|p| obj(p, "round"));
        let prev_diff = prev_round.is_some_and(|pr| {
            pr.contains_key("bomb") && pr.get("bomb").and_then(Value::as_str) != bomb.as_deref()
        });
        let added_round_true = added.and_then(|a| a.get("round")).and_then(Value::as_bool) == Some(true);
        let added_bomb_true =
            added.and_then(|a| obj(a, "round")).and_then(|ar| ar.get("bomb")).and_then(Value::as_bool)
                == Some(true);
        Some(prev_diff || added_round_true || added_bomb_true)
    } else {
        None
    };

    let round = r
        .and_then(|x| x.get("phase"))
        .and_then(Value::as_str)
        .filter(|s| matches!(*s, "freezetime" | "live" | "over"))
        .map(str::to_owned);
    let win_team = r
        .and_then(|x| x.get("win_team"))
        .and_then(Value::as_str)
        .filter(|s| matches!(*s, "CT" | "T"))
        .map(str::to_owned);
    let full = prev.is_none_or(JsonMap::is_empty) && added.is_none_or(JsonMap::is_empty);
    let prev_map_phase = prev.and_then(|p| obj(p, "map")).and_then(|pm| clean_text(pm.get("phase")));

    Ok(Payload { map: map_snap, round, win_team, bomb, bomb_changed, me, full, prev_map_phase })
}

fn new_match(s: &OnMap, m: &MapSnap, prev_phase: Option<&str>) -> bool {
    m.name != s.name
        || (s.phase.as_deref() == Some("gameover") && m.phase.as_deref() != Some("gameover"))
        || (s.had_live && (m.phase.as_deref() == Some("warmup") || prev_phase == Some("warmup")))
        || (s.completed.is_some() && m.round.is_some() && m.round < s.completed)
}

fn headshot(kills: i64, before: Option<i64>, after: Option<i64>) -> Option<bool> {
    if kills != 1 {
        return None;
    }
    let (b, a) = (before?, after?);
    if a == b + 1 {
        Some(true)
    } else if a == b {
        Some(false)
    } else {
        None
    }
}

fn round_result(win_team: Option<&str>, team: Option<&str>) -> Option<&'static str> {
    let (w, t) = (win_team?, team?);
    Some(if w == t { "won" } else { "lost" })
}

pub fn step(s: State, p: &Payload, at: f64) -> std::result::Result<(State, Vec<Value>), Refused> {
    let was_open = s.as_ref().is_some_and(|st| st.phase.as_deref() != Some("gameover"));
    let Some(ref m) = p.map else {
        return Ok((None, if was_open { vec![json!({"at": at, "kind": "map"})] } else { Vec::new() }));
    };

    let is_new = s.as_ref().is_none_or(|st| new_match(st, m, p.prev_map_phase.as_deref()));
    let old = if is_new { None } else { s.as_ref() };

    let mut opens = if is_new { vec![json!({"at": at, "kind": "map", "name": m.name})] } else { Vec::new() };
    let mut moments = Vec::new();
    let mut overs = Vec::new();
    let mut ends = Vec::new();

    let was_live = p.prev_map_phase.as_deref() == Some("live")
        || old.is_some_and(|o| o.phase.as_deref() == Some("live"));
    let counting = m.phase.as_deref() == Some("live") || was_live;
    let became_live = m.phase.as_deref() == Some("live")
        && (old.is_none()
            || old.is_some_and(|o| o.phase.as_deref() != Some("live"))
            || p.prev_map_phase.as_deref().is_some_and(|ph| ph != "live"));
    let fresh = old.is_none() || p.full || became_live;

    let mut cur = old.and_then(|o| o.round.clone());
    let mut round_opened = false;
    if counting
        && m.phase.as_deref() == Some("live")
        && let (Some(rphase @ ("freezetime" | "live")), Some(mround)) = (p.round.as_deref(), m.round)
    {
        let n = mround + 1;
        if cur.as_ref().is_none_or(|c| c.number != n || c.phase == "over") {
            opens.push(json!({"at": at, "kind": "round", "number": n, "phase": rphase}));
            cur = Some(RoundState { number: n, phase: rphase.to_owned(), team: None });
            round_opened = true;
        } else if let Some(ref mut c) = cur
            && c.phase != rphase
        {
            opens.push(json!({"at": at, "kind": "round", "number": n, "phase": rphase}));
            c.phase = rphase.to_owned();
        }
    }

    if let (Some(c), Some(me)) = (&mut cur, &p.me)
        && let Some(ref team) = me.team
        && (m.phase.as_deref() == Some("live") || c.team.is_none())
    {
        c.team = Some(team.clone());
    }

    let before = if fresh { None } else { old.and_then(|o| o.counts.as_ref()) };
    let now = p.me.as_ref().and_then(|me| me.counts.as_ref());
    if counting
        && let (Some(b), Some(n)) = (before, now)
        && n.kills >= b.kills
        && n.deaths >= b.deaths
    {
        let kills = (n.kills - b.kills) as usize;
        let deaths = (n.deaths - b.deaths) as usize;
        if kills + deaths > MAX_MOMENTS_PER_POST {
            return Err(Refused::new(400, "kill and death count jumped too far"));
        }
        let before_hs = if round_opened { None } else { b.hs };
        let hs = headshot(kills as i64, before_hs, n.hs);
        let weapon = p.me.as_ref().and_then(|me| me.weapon.clone());
        for _ in 0..kills {
            moments.push(json!({"at": at, "kind": "kill", "weapon": weapon, "headshot": hs}));
        }
        for _ in 0..deaths {
            moments.push(json!({"at": at, "kind": "death"}));
        }
    }

    let bomb_changed = p.bomb_changed.unwrap_or_else(|| s.as_ref().is_some_and(|st| p.bomb != st.bomb));
    if counting
        && bomb_changed
        && let Some(ref b) = p.bomb
        && bomb_text(b).is_some()
    {
        moments.push(json!({"at": at, "kind": "bomb", "state": b}));
    }

    if counting
        && p.round.as_deref() == Some("over")
        && let Some(ref mut c) = cur
        && c.phase != "over"
        && m.round.is_none_or(|mr| mr <= c.number)
    {
        let mut ev = JsonMap::new();
        ev.insert("at".into(), json!(at));
        ev.insert("kind".into(), json!("round"));
        ev.insert("number".into(), json!(c.number));
        ev.insert("phase".into(), json!("over"));
        if let Some(res) = round_result(p.win_team.as_deref(), c.team.as_deref()) {
            ev.insert("result".into(), json!(res));
        }
        overs.push(Value::Object(ev));
        c.phase = "over".into();
    }

    if m.phase.as_deref() == Some("gameover") && old.is_none_or(|o| o.phase.as_deref() != Some("gameover")) {
        ends.push(json!({"at": at, "kind": "map"}));
    }

    let completed = m.round.or_else(|| old.and_then(|o| o.completed));
    let had_live = old.is_some_and(|o| o.had_live) || m.phase.as_deref() == Some("live");
    let next_counts = if m.phase.as_deref() == Some("live") { now.cloned() } else { None };
    let next_state = Some(OnMap {
        name: m.name.clone(),
        phase: m.phase.clone(),
        completed,
        had_live,
        round: cur,
        bomb: p.bomb.clone(),
        counts: next_counts,
    });
    opens.extend(moments);
    opens.extend(overs);
    opens.extend(ends);
    Ok((next_state, opens))
}

fn status_phrase(code: u16) -> &'static str {
    match code {
        200 => "OK",
        400 => "Bad Request",
        401 => "Unauthorized",
        403 => "Forbidden",
        405 => "Method Not Allowed",
        413 => "Payload Too Large",
        500 => "Internal Server Error",
        _ => "Error",
    }
}

fn write_reply(stream: &mut TcpStream, status: u16, reason: Option<&str>, allow: Option<&str>) {
    if let Some(r) = reason {
        log_line(&format!("cs2 collector: refused ({status}): {r}"));
    }
    let mut head =
        format!("HTTP/1.1 {status} {}\r\nContent-Length: 0\r\nConnection: close\r\n", status_phrase(status));
    if let Some(a) = allow {
        head.push_str(&format!("Allow: {a}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.flush();
}

fn handle_connection<F>(stream: TcpStream, token: &str, state: &mut State, emit: &F)
where
    F: Fn(&[Value]) -> Result<()>,
{
    let _ = stream.set_read_timeout(Some(REQUEST_TIMEOUT));
    let _ = stream.set_write_timeout(Some(REQUEST_TIMEOUT));
    let mut writer = match stream.try_clone() {
        Ok(s) => s,
        Err(_) => return,
    };
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    match reader.read_line(&mut request_line) {
        Ok(0) | Err(_) => return,
        Ok(_) => {}
    }
    let mut parts = request_line.trim_end_matches(['\r', '\n']).split_whitespace();
    let Some(method) = parts.next() else {
        write_reply(&mut writer, 400, Some("bad request line"), None);
        return;
    };
    let _path = parts.next();
    let version = parts.next().unwrap_or("HTTP/1.0");

    let mut content_length: Option<String> = None;
    let mut expect_100 = false;
    let mut header_count = 0usize;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => return,
            Ok(_) => {}
        }
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            break;
        }
        header_count += 1;
        if header_count > 128 {
            write_reply(&mut writer, 400, Some("too many headers"), None);
            return;
        }
        if let Some((k, v)) = trimmed.split_once(':') {
            let k_low = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if k_low == "content-length" {
                content_length = Some(val.to_owned());
            } else if k_low == "expect" && val.eq_ignore_ascii_case("100-continue") {
                expect_100 = true;
            }
        }
    }

    if method != "POST" {
        write_reply(&mut writer, 405, Some(&format!("{method} not allowed")), Some("POST"));
        return;
    }

    let len = match content_length {
        None => {
            write_reply(&mut writer, 400, Some("missing Content-Length"), None);
            return;
        }
        Some(raw) => match raw.parse::<usize>() {
            Ok(n) if n <= MAX_BODY => n,
            Ok(_) => {
                write_reply(&mut writer, 413, Some("body too large"), None);
                return;
            }
            Err(_) => {
                write_reply(&mut writer, 400, Some("invalid Content-Length"), None);
                return;
            }
        },
    };

    if expect_100 && version == "HTTP/1.1" {
        if writer.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").is_err() || writer.flush().is_err() {
            return;
        }
    }

    let at = round_n(now_epoch(), 3);
    let mut body = vec![0u8; len];
    if reader.read_exact(&mut body).is_err() {
        write_reply(&mut writer, 400, Some("incomplete body"), None);
        return;
    }

    let payload = match check(&body, token) {
        Ok(p) => p,
        Err(refused) => {
            write_reply(&mut writer, refused.status, Some(&refused.reason), None);
            return;
        }
    };

    let (next_state, events) = match step(state.clone(), &payload, at) {
        Ok(res) => res,
        Err(refused) => {
            write_reply(&mut writer, refused.status, Some(&refused.reason), None);
            return;
        }
    };

    if !events.is_empty()
        && let Err(e) = emit(&events)
    {
        write_reply(&mut writer, 500, Some(&format!("could not write events: {e}")), None);
        return;
    }
    *state = next_state;
    write_reply(&mut writer, 200, None, None);
}

pub struct Listener {
    addr: SocketAddr,
    closing: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Listener {
    pub fn start<F>(port: u16, token: String, emit: F) -> Result<Self>
    where
        F: Fn(&[Value]) -> Result<()> + Send + 'static,
    {
        let listener = TcpListener::bind(("127.0.0.1", port))?;
        let addr = listener.local_addr()?;
        let closing = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&closing);

        let thread = thread::Builder::new().name("cs2-gsi".into()).spawn(move || {
            let mut state: State = None;
            for stream in listener.incoming() {
                if flag.load(Ordering::Acquire) {
                    break;
                }
                if let Ok(conn) = stream {
                    handle_connection(conn, &token, &mut state, &emit);
                }
            }
        })?;
        Ok(Self { addr, closing, thread: Some(thread) })
    }

    pub fn port(&self) -> u16 {
        self.addr.port()
    }

    pub fn close(&mut self) {
        if self.closing.swap(true, Ordering::AcqRel) {
            return;
        }
        let _ = TcpStream::connect(self.addr);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.close();
    }
}

pub fn token_path(cfg: &Config) -> PathBuf {
    cfg.home.join(".config/pepite/cs2.token")
}

pub fn read_token(cfg: &Config) -> Option<String> {
    let text = fs::read_to_string(token_path(cfg)).ok()?;
    let trimmed = text.trim();
    valid_token(trimmed).then(|| trimmed.to_owned())
}

fn require_port(cfg: &Config) -> Result<u16> {
    match cfg.cs2_port {
        Some(p) if p >= 1 => Ok(p),
        _ => bail!("PEPITE_CS2_PORT must be a port number from 1 to 65535"),
    }
}

pub fn collect<F>(cfg: &Config, emit: F) -> Result<Listener>
where
    F: Fn(&[Value]) -> Result<()> + Send + 'static,
{
    let Some(token) = read_token(cfg) else {
        bail!("no CS2 auth token at {}; run 'pepite setup cs2'", token_path(cfg).display());
    };
    let port = require_port(cfg)?;
    Listener::start(port, token, emit)
}

#[derive(Debug, Clone)]
pub enum VdfValue {
    Str(String),
    Block(BTreeMap<String, VdfValue>),
}

impl VdfValue {
    fn as_block(&self) -> Option<&BTreeMap<String, VdfValue>> {
        match self {
            Self::Block(m) => Some(m),
            Self::Str(_) => None,
        }
    }

    fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            Self::Block(_) => None,
        }
    }
}

fn unescape_vdf(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(next) = chars.next()
        {
            if next == '"' || next == '\\' {
                out.push(next);
            } else {
                out.push('\\');
                out.push(next);
            }
        } else {
            out.push(c);
        }
    }
    out
}

pub fn parse_vdf(text: &str) -> Result<BTreeMap<String, VdfValue>> {
    enum Tok {
        Str(String),
        Brace(char),
    }
    let clean = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut tokens = Vec::new();
    for caps in VDF_TOKEN_RE.captures_iter(clean) {
        if let Some(m) = caps.get(1) {
            tokens.push(Tok::Str(unescape_vdf(m.as_str())));
        } else if let Some(m) = caps.get(2) {
            tokens.push(Tok::Brace(m.as_str().chars().next().unwrap()));
        } else if let Some(m) = caps.get(3) {
            tokens.push(Tok::Str(m.as_str().to_owned()));
        }
    }

    fn parse_block(
        tokens: &[Tok],
        mut i: usize,
        nested: bool,
    ) -> Result<(BTreeMap<String, VdfValue>, usize)> {
        let mut out = BTreeMap::new();
        while i < tokens.len() {
            let key = match &tokens[i] {
                Tok::Brace('}') if nested => return Ok((out, i + 1)),
                Tok::Brace(c) => bail!("unexpected '{c}'"),
                Tok::Str(s) => s.clone(),
            };
            i += 1;
            ensure!(i < tokens.len(), "missing value for '{key}'");
            match &tokens[i] {
                Tok::Brace('{') => {
                    let (inner, next_i) = parse_block(tokens, i + 1, true)?;
                    out.insert(key, VdfValue::Block(inner));
                    i = next_i;
                }
                Tok::Brace(c) => bail!("unexpected '{c}'"),
                Tok::Str(s) => {
                    out.insert(key, VdfValue::Str(s.clone()));
                    i += 1;
                }
            }
        }
        ensure!(!nested, "unclosed block");
        Ok((out, i))
    }

    let (doc, _) = parse_block(&tokens, 0, false)?;
    Ok(doc)
}

fn library_roots(home: &Path) -> Vec<PathBuf> {
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut roots = Vec::new();
    let mut add = |p: PathBuf| {
        if seen.insert(p.clone()) {
            roots.push(p);
        }
    };

    for rel in STEAM_ROOTS {
        let root = home.join(rel);
        let vdf = root.join("steamapps/libraryfolders.vdf");
        if let Ok(text) = fs::read_to_string(&vdf)
            && let Ok(doc) = parse_vdf(&text)
            && let Some(libs) = doc
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("libraryfolders"))
                .and_then(|(_, v)| v.as_block())
        {
            let mut modern: Vec<(bool, PathBuf)> = libs
                .values()
                .filter_map(|v| {
                    let block = v.as_block()?;
                    let path = block.get("path")?.as_str()?;
                    let has_cs2 = block
                        .get("apps")
                        .and_then(VdfValue::as_block)
                        .is_some_and(|apps| apps.contains_key(&APP_ID.to_string()));
                    Some((!has_cs2, PathBuf::from(path)))
                })
                .collect();
            modern.sort_by_key(|(not_cs2, _)| *not_cs2);
            for (_, p) in modern {
                add(p);
            }
            for (k, v) in libs {
                if !k.is_empty()
                    && k.bytes().all(|b| b.is_ascii_digit())
                    && let Some(p) = v.as_str()
                {
                    add(PathBuf::from(p));
                }
            }
        }
        add(root);
    }
    roots
}

fn cfg_path(cfg: &Config) -> Result<PathBuf> {
    if let Some(ref cs2) = cfg.cs2 {
        let cfg_dir = cs2.join("game/csgo/cfg");
        if cfg_dir.is_dir() {
            return Ok(cfg_dir.join(CFG_NAME));
        }
        bail!("no game/csgo/cfg in PEPITE_CS2={}", cs2.display());
    }
    for lib in library_roots(&cfg.home) {
        let cfg_dir = lib.join("steamapps/common").join(CS2_FOLDER).join("game/csgo/cfg");
        if cfg_dir.is_dir() {
            return Ok(cfg_dir.join(CFG_NAME));
        }
    }
    bail!("Counter-Strike 2 not found in Steam libraries; set PEPITE_CS2 to its folder")
}

fn cfg_token(path: &Path) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    let doc = parse_vdf(&text).ok()?;
    let token = doc.get("pepite")?.as_block()?.get("auth")?.as_block()?.get("token")?.as_str()?;
    valid_token(token).then(|| token.to_owned())
}

fn render_cfg(port: u16, token: &str) -> Vec<u8> {
    let mut data = String::new();
    for name in COMPONENTS {
        data.push_str(&format!("\t\t\"{name}\"\t\"1\"\n"));
    }
    format!(
        "\"pepite\"\n\
         {{\n\
         \t\"uri\"\t\"http://127.0.0.1:{port}\"\n\
         \t\"timeout\"\t\"5.0\"\n\
         \t\"buffer\"\t\"0.1\"\n\
         \t\"throttle\"\t\"0.1\"\n\
         \t\"heartbeat\"\t\"30.0\"\n\
         \t\"auth\"\n\
         \t{{\n\
         \t\t\"token\"\t\"{token}\"\n\
         \t}}\n\
         \t\"data\"\n\
         \t{{\n\
         {data}\
         \t}}\n\
         }}\n"
    )
    .into_bytes()
}

fn write_private(path: &Path, data: &[u8]) -> Result<()> {
    if path.is_file() {
        let same_mode = {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::metadata(path).is_ok_and(|m| m.permissions().mode() & 0o777 == 0o600)
            }
            #[cfg(not(unix))]
            {
                true
            }
        };
        if same_mode && fs::read(path).ok().as_deref() == Some(data) {
            return Ok(());
        }
    }
    let parent = path.parent().context("missing parent dir")?;
    fs::create_dir_all(parent)?;
    let mut tmp = tempfile::Builder::new().prefix(".pepite-").suffix(".tmp").tempfile_in(parent)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o600));
    }
    tmp.write_all(data)?;
    tmp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

pub fn setup(cfg: &Config) -> Result<PathBuf> {
    let port = require_port(cfg)?;
    let cfg_file = cfg_path(cfg)?;
    let tok_file = token_path(cfg);
    let parent = tok_file.parent().context("missing config dir")?;
    fs::create_dir_all(parent)?;

    #[cfg(unix)]
    let _lock = {
        use std::os::unix::io::AsRawFd;
        let dir = File::open(parent)?;
        let rc = unsafe { libc::flock(dir.as_raw_fd(), libc::LOCK_EX) };
        ensure!(rc == 0, "could not lock config directory");
        dir
    };

    let token = read_token(cfg)
        .or_else(|| cfg_token(&cfg_file))
        .unwrap_or_else(|| Uuid::new_v4().simple().to_string());
    write_private(&tok_file, format!("{token}\n").as_bytes())?;
    write_private(&cfg_file, &render_cfg(port, &token))?;
    Ok(cfg_file)
}

use pepite_core::core::{
    config::Config,
    games::cs2::collect::{Listener, parse_vdf, read_token, setup, token_path},
};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};

fn http_request(port: u16, method: &str, body: Option<&[u8]>, extra_headers: &str) -> u16 {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let payload = body.unwrap_or(&[]);
    let mut req = format!("{method} / HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n{extra_headers}");
    if body.is_some() {
        req.push_str(&format!("Content-Length: {}\r\n", payload.len()));
    }
    req.push_str("\r\n");
    stream.write_all(req.as_bytes()).unwrap();
    if !payload.is_empty() {
        stream.write_all(payload).unwrap();
    }
    stream.flush().unwrap();
    let mut resp = String::new();
    let _ = stream.read_to_string(&mut resp);
    resp.lines()
        .filter(|l| l.starts_with("HTTP/"))
        .last()
        .and_then(|l| l.split_whitespace().nth(1))
        .and_then(|code| code.parse::<u16>().ok())
        .unwrap_or(0)
}

#[test]
fn cs2_gsi_listener_validates_auth_and_emits_events() {
    let token = "test_secret_token_123456";
    let emitted: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let emitted_ref = Arc::clone(&emitted);
    let mut listener = Listener::start(0, token.into(), move |events| {
        emitted_ref.lock().unwrap().extend_from_slice(events);
        Ok(())
    })
    .unwrap();
    let port = listener.port();

    // Non-POST rejected with 405
    assert_eq!(http_request(port, "GET", None, ""), 405);
    // Missing Content-Length rejected with 400
    assert_eq!(http_request(port, "POST", None, ""), 400);
    // Wrong token rejected with 401
    let bad_tok =
        serde_json::to_vec(&json!({"auth": {"token": "wrong"}, "provider": {"appid": 730}})).unwrap();
    assert_eq!(http_request(port, "POST", Some(&bad_tok), ""), 401);
    // Wrong appid rejected with 403
    let bad_app = serde_json::to_vec(&json!({"auth": {"token": token}, "provider": {"appid": 440}})).unwrap();
    assert_eq!(http_request(port, "POST", Some(&bad_app), ""), 403);

    // Full baseline snapshot on de_mirage live round 1
    let base = json!({
        "auth": {"token": token},
        "provider": {"appid": 730, "steamid": "76561198000000001"},
        "map": {"name": "de_mirage", "phase": "live", "round": 0},
        "round": {"phase": "live"},
        "player": {
            "steamid": "76561198000000001",
            "team": "CT",
            "state": {"round_killhs": 0},
            "match_stats": {"kills": 0, "deaths": 0},
            "weapons": {"w0": {"name": "weapon_ak47", "state": "active"}}
        }
    });
    assert_eq!(http_request(port, "POST", Some(&serde_json::to_vec(&base).unwrap()), ""), 200);

    // Delta with 1 headshot kill + bomb planted (with Expect: 100-continue)
    let kill_delta = json!({
        "auth": {"token": token},
        "provider": {"appid": 730, "steamid": "76561198000000001"},
        "map": {"name": "de_mirage", "phase": "live", "round": 0},
        "round": {"phase": "live", "bomb": "planted"},
        "player": {
            "steamid": "76561198000000001",
            "team": "CT",
            "state": {"round_killhs": 1},
            "match_stats": {"kills": 1, "deaths": 0},
            "weapons": {"w0": {"name": "weapon_ak47", "state": "active"}}
        },
        "previously": {"player": {"match_stats": {"kills": 0}}},
        "added": {"round": {"bomb": true}}
    });
    assert_eq!(
        http_request(
            port,
            "POST",
            Some(&serde_json::to_vec(&kill_delta).unwrap()),
            "Expect: 100-continue\r\n"
        ),
        200
    );

    // Round over won
    let over = json!({
        "auth": {"token": token},
        "provider": {"appid": 730, "steamid": "76561198000000001"},
        "map": {"name": "de_mirage", "phase": "live", "round": 1},
        "round": {"phase": "over", "win_team": "CT"},
        "previously": {"round": {"phase": "live"}}
    });
    assert_eq!(http_request(port, "POST", Some(&serde_json::to_vec(&over).unwrap()), ""), 200);

    listener.close();

    let evs = emitted.lock().unwrap();
    let kinds: Vec<&str> = evs.iter().map(|e| e["kind"].as_str().unwrap()).collect();
    assert_eq!(kinds, vec!["map", "round", "kill", "bomb", "round"]);
    assert_eq!(evs[0]["name"], "de_mirage");
    assert_eq!(evs[2]["weapon"], "weapon_ak47");
    assert_eq!(evs[2]["headshot"], true);
    assert_eq!(evs[3]["state"], "planted");
    assert_eq!(evs[4]["phase"], "over");
    assert_eq!(evs[4]["result"], "won");
}

#[test]
fn cs2_setup_discovers_steam_library_and_is_idempotent() {
    let tmp = tempfile::tempdir().unwrap();
    let steam = tmp.path().join(".local/share/Steam");
    let cs2_cfg_dir = steam.join("steamapps/common/Counter-Strike Global Offensive/game/csgo/cfg");
    fs::create_dir_all(&cs2_cfg_dir).unwrap();
    let vdf_path = steam.join("steamapps/libraryfolders.vdf");
    fs::create_dir_all(vdf_path.parent().unwrap()).unwrap();
    fs::write(
        &vdf_path,
        format!(
            "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t\t\"apps\"\n\t\t{{\n\t\t\t\"730\"\t\t\"1\"\n\t\t}}\n\t}}\n}}\n",
            steam.display()
        ),
    )
    .unwrap();

    let mut env = HashMap::new();
    env.insert("HOME".into(), tmp.path().to_string_lossy().into_owned());
    env.insert("PEPITE_CS2_PORT".into(), "8799".into());
    let cfg = Config::from_map(&env).unwrap();

    let written = setup(&cfg).unwrap();
    assert_eq!(written, cs2_cfg_dir.join("gamestate_integration_pepite.cfg"));
    let tok1 = read_token(&cfg).expect("token missing");
    assert!(token_path(&cfg).is_file());
    let content = fs::read_to_string(&written).unwrap();
    assert!(content.contains("http://127.0.0.1:8799"));
    assert!(content.contains(&tok1));
    assert!(parse_vdf(&content).is_ok());

    // Re-running setup keeps the same token
    let written2 = setup(&cfg).unwrap();
    assert_eq!(written2, written);
    assert_eq!(read_token(&cfg).unwrap(), tok1);
}

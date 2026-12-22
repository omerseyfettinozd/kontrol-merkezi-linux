//! Connection to r9td: `hello`, `session_register` (polkit-checked), then session
//! events and audio frames. Reconnects every 2 s; the registration lives exactly as
//! long as this connection (no persistent `session_ready` flag).

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::json;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;
use tokio::sync::mpsc;

use r9t_protocol::rpc::SessionEvent;

pub enum Outgoing {
    Event(SessionEvent),
    Frame(Vec<[u8; 3]>),
}

/// Open game windows: Hyprland address → (class, executable).
pub type Games = Arc<Mutex<BTreeMap<String, (String, String)>>>;

/// What a (re)connected r9td has to be told, and the capture it can turn down.
pub struct State {
    pub idle: Arc<AtomicBool>,
    pub games: Games,
    /// The open windows have been listed: only then does "no game" mean anything.
    pub scanned: Arc<AtomicBool>,
    pub audio_on: Arc<AtomicBool>,
}

impl State {
    /// Events that bring a fresh r9td up to date.
    fn current(&self) -> Vec<SessionEvent> {
        let mut events = vec![SessionEvent::Idle { idle: self.idle.load(Ordering::Relaxed) }];
        let games = self.games.lock().unwrap_or_else(|p| p.into_inner());
        if games.is_empty() && self.scanned.load(Ordering::Acquire) {
            events.push(SessionEvent::GameStopped);
        }
        events.extend(games.values().map(|(class, executable)| SessionEvent::GameStarted { executable: executable.clone(), class: class.clone() }));
        events
    }
}

/// 2 s of refused frames in a row (20 per second).
const MAX_REFUSED: u32 = 40;
/// r9td away this long: nobody will take the frames.
const DOWN_LIMIT: Duration = Duration::from_secs(10);

/// Watches the replies to `rgb_frame` requests; they arrive in request order.
#[derive(Default)]
struct Refusals {
    waiting: VecDeque<u64>,
    in_a_row: u32,
}

impl Refusals {
    fn sent(&mut self, id: u64) {
        self.waiting.push_back(id);
    }

    /// True when capture should stop. Error replies (e.g. busy before sleep) and
    /// replies to other requests neither count nor reset.
    fn reply(&mut self, v: &serde_json::Value) -> bool {
        let Some(id) = v["id"].as_u64() else { return false };
        while self.waiting.front().is_some_and(|&w| w < id) {
            self.waiting.pop_front();
        }
        if self.waiting.front() != Some(&id) {
            return false;
        }
        self.waiting.pop_front();
        match v["result"]["accepted"].as_bool() {
            Some(true) => self.in_a_row = 0,
            Some(false) => self.in_a_row += 1,
            None => {}
        }
        if self.in_a_row < MAX_REFUSED {
            return false;
        }
        self.in_a_row = 0;
        true
    }
}

pub async fn run(socket: String, desktop: String, mut rx: mpsc::Receiver<Outgoing>, connected: Arc<AtomicBool>, last_error: Arc<std::sync::Mutex<String>>, state: State) {
    let session_id = std::env::var("XDG_SESSION_ID").unwrap_or_default();
    let mut next_id: u64 = 1;
    let mut down_since: Option<Instant> = None;
    loop {
        if down_since.get_or_insert_with(Instant::now).elapsed() > DOWN_LIMIT {
            state.audio_on.store(false, Ordering::Release);
        }
        match UnixStream::connect(&socket).await {
            Ok(stream) => {
                let (rd, mut wr) = stream.into_split();
                let mut lines = BufReader::new(rd).lines();
                let hello = line(&mut next_id, "hello", json!({"protocol_version": r9t_protocol::PROTOCOL_VERSION, "client": "r9t-session"}));
                let reg = line(&mut next_id, "session_register", json!({"logind_session_id": session_id, "desktop": desktop, "pid": std::process::id()}));
                let reg_id = next_id;
                if wr.write_all(hello.as_bytes()).await.is_err() || wr.write_all(reg.as_bytes()).await.is_err() {
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    continue;
                }
                // The registration reply decides whether we are connected.
                let mut registered = false;
                let mut read_only = false;
                for _ in 0..2 {
                    match tokio::time::timeout(Duration::from_secs(30), lines.next_line()).await {
                        Ok(Ok(Some(l))) => {
                            let v: serde_json::Value = serde_json::from_str(&l).unwrap_or_default();
                            if v["id"] == json!(reg_id) {
                                registered = v.get("result").is_some();
                                read_only = v["error"]["code"] == json!(r9t_protocol::rpc::code::READ_ONLY);
                                if !registered {
                                    *last_error.lock().unwrap_or_else(|p| p.into_inner()) = v["error"]["message"].as_str().unwrap_or("kayıt reddedildi").to_owned();
                                }
                            }
                        }
                        _ => break,
                    }
                }
                if read_only {
                    state.audio_on.store(false, Ordering::Release);
                    // Shadow r9td refuses registration until it restarts in control
                    // mode, which closes this socket. Retrying every few seconds only
                    // floods the audit log; wait for the close (or 5 min).
                    let _ = tokio::time::timeout(Duration::from_secs(300), async {
                        while let Ok(Some(_)) = lines.next_line().await {}
                    })
                    .await;
                    // Soket hemen kapanırsa bekleme anında biter ve continue döngü
                    // sonundaki 2 sn uykuyu atlar; spin'i önlemek için burada bekle.
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    continue;
                }
                if !registered {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    continue;
                }
                connected.store(true, Ordering::Relaxed);
                last_error.lock().unwrap_or_else(|p| p.into_inner()).clear();
                down_since = None;
                // r9td yokken biriken kareler ve olaylar bayat: kuyruğu boşalt, güncel
                // boşta/oyun durumunu gönder (yeniden başlayan r9td bunları bilmez).
                while rx.try_recv().is_ok() {}
                for e in state.current() {
                    let line = line(&mut next_id, "session_event", json!({"event": e}));
                    if wr.write_all(line.as_bytes()).await.is_err() {
                        break;
                    }
                }
                let mut refusals = Refusals::default();
                loop {
                    tokio::select! {
                        out = rx.recv() => {
                            let Some(out) = out else { return };
                            let line = match out {
                                Outgoing::Event(e) => line(&mut next_id, "session_event", json!({"event": e})),
                                Outgoing::Frame(f) => {
                                    let l = line(&mut next_id, "rgb_frame", json!({"colors": f}));
                                    refusals.sent(next_id);
                                    l
                                }
                            };
                            if wr.write_all(line.as_bytes()).await.is_err() { break; }
                        }
                        l = lines.next_line() => {
                            match l {
                                Ok(Some(l)) => {
                                    if refusals.reply(&serde_json::from_str(&l).unwrap_or_default()) {
                                        // Klavyede artık başka efekt ya da renk var.
                                        state.audio_on.store(false, Ordering::Release);
                                    }
                                }
                                _ => break,
                            }
                        }
                    }
                }
                connected.store(false, Ordering::Relaxed);
            }
            Err(e) => {
                *last_error.lock().unwrap_or_else(|p| p.into_inner()) = format!("r9td: {e}");
            }
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

fn line(next_id: &mut u64, method: &str, params: serde_json::Value) -> String {
    *next_id += 1;
    format!("{}\n", json!({"jsonrpc": "2.0", "id": *next_id, "method": method, "params": params}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_stops_only_after_consecutive_refusals() {
        let mut r = Refusals::default();
        let mut feed = |id: u64, v: serde_json::Value| {
            r.sent(id);
            r.reply(&v)
        };
        let no = |id: u64| json!({"id": id, "result": {"accepted": false}});
        for id in 1..MAX_REFUSED as u64 {
            assert!(!feed(id, no(id)));
        }
        assert!(!feed(100, json!({"id": 100, "result": {"accepted": true}})), "kabul sayacı sıfırlar");
        for id in 101..100 + MAX_REFUSED as u64 {
            assert!(!feed(id, no(id)));
        }
        assert!(!feed(200, json!({"id": 200, "error": {"code": -32003}})));
        assert!(feed(201, no(201)));
        // Kare olmayan bir isteğin yanıtı sayılmaz.
        assert!(!r.reply(&no(999)));
    }

    #[test]
    fn current_state_is_resent() {
        let state = State { idle: Arc::new(AtomicBool::new(true)), games: Games::default(), scanned: Arc::default(), audio_on: Arc::default() };
        assert_eq!(state.current(), vec![SessionEvent::Idle { idle: true }], "windows not listed yet: nothing to say about games");
        state.scanned.store(true, Ordering::Release);
        assert_eq!(state.current(), vec![SessionEvent::Idle { idle: true }, SessionEvent::GameStopped]);
        state.games.lock().unwrap().insert("a".into(), ("steam_app_1".into(), "/g".into()));
        assert_eq!(state.current()[1..], [SessionEvent::GameStarted { executable: "/g".into(), class: "steam_app_1".into() }]);
    }
}

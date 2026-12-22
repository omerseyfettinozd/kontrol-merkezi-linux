//! Hyprland IPC: `.socket.sock` requests (`j/monitors`, `j/clients`, `keyword monitor`,
//! or `eval hl.monitor(...)` under a Lua config) and the `.socket2.sock` event stream.
//! No extra crate: plain Unix sockets.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

use r9t_protocol::session::OutputState;

pub fn dir() -> Option<PathBuf> {
    let sig = std::env::var_os("HYPRLAND_INSTANCE_SIGNATURE")?;
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")?;
    let d = PathBuf::from(runtime).join("hypr").join(sig);
    d.join(".socket.sock").exists().then_some(d)
}

pub fn request(cmd: &str) -> std::io::Result<String> {
    let d = dir().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "Hyprland yok"))?;
    let mut s = UnixStream::connect(d.join(".socket.sock"))?;
    s.set_read_timeout(Some(Duration::from_secs(2)))?;
    s.write_all(cmd.as_bytes())?;
    let mut out = String::new();
    s.read_to_string(&mut out)?;
    Ok(out)
}

pub fn json(cmd: &str) -> std::io::Result<Value> {
    serde_json::from_str(&request(&format!("j/{cmd}"))?).map_err(std::io::Error::other)
}

/// `2560x1600@300.00Hz` → (2560, 1600, 300.0)
pub fn parse_mode(m: &str) -> Option<(u32, u32, f32)> {
    let (res, hz) = m.split_once('@')?;
    let (w, h) = res.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?, hz.trim_end_matches("Hz").parse().ok()?))
}

pub fn outputs_from(v: &Value) -> Vec<OutputState> {
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| {
            let (w, h) = (m["width"].as_u64()? as u32, m["height"].as_u64()? as u32);
            let mut available: Vec<f32> = m["availableModes"]
                .as_array()?
                .iter()
                .filter_map(|x| parse_mode(x.as_str()?))
                .filter(|(mw, mh, _)| (*mw, *mh) == (w, h))
                .map(|(_, _, hz)| hz)
                .collect();
            available.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            available.dedup();
            Some(OutputState { name: m["name"].as_str()?.to_owned(), width: w, height: h, refresh_hz: m["refreshRate"].as_f64()? as f32, available_hz: available })
        })
        .collect()
}

pub fn outputs() -> std::io::Result<Vec<OutputState>> {
    Ok(outputs_from(&json("monitors")?))
}

// A monitor rule resets every field it does not name, so the colour settings that
// `j/monitors` reports are repeated (names checked against Hyprland 0.57.2 sources).
// Left out on purpose: `vrr` (reported value is the momentary state; unset follows
// `misc.vrr`), `mirror` (a mirroring output is not listed here) and what
// `j/monitors` does not report (sdr_eotf, icc, luminance and support overrides).

fn ten_bit(m: &Value) -> bool {
    m["currentFormat"].as_str().is_some_and(|f| f.contains("2101010"))
}

/// `colorManagementPreset` when it is not the rule default.
fn colour_preset(m: &Value) -> Option<&str> {
    m["colorManagementPreset"].as_str().filter(|c| !c.is_empty() && *c != "srgb" && c.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// (`j/monitors` field, rule key, rule default); the first two also exist in `.conf`.
const SDR_FIELDS: [(&str, &str, f64); 4] =
    [("sdrBrightness", "sdrbrightness", 1.0), ("sdrSaturation", "sdrsaturation", 1.0), ("sdrMinLuminance", "sdr_min_luminance", 0.2), ("sdrMaxLuminance", "sdr_max_luminance", 80.0)];

fn changed(m: &Value, field: &str, default: f64) -> Option<f64> {
    m[field].as_f64().filter(|v| (v - default).abs() > 0.001)
}

/// `keyword monitor` line that keeps position, scale, transform and colour settings,
/// changing only Hz.
pub fn monitor_rule(m: &Value, hz: f32) -> Option<String> {
    let name = m["name"].as_str()?;
    let (w, h) = (m["width"].as_u64()?, m["height"].as_u64()?);
    let (x, y) = (m["x"].as_i64()?, m["y"].as_i64()?);
    let scale = m["scale"].as_f64()?;
    let transform = m["transform"].as_i64().unwrap_or(0);
    let mut rule = format!("{name},{w}x{h}@{hz:.2},{x}x{y},{scale}");
    if transform != 0 {
        rule.push_str(&format!(",transform,{transform}"));
    }
    if ten_bit(m) {
        rule.push_str(",bitdepth,10");
    }
    if let Some(cm) = colour_preset(m) {
        rule.push_str(&format!(",cm,{cm}"));
    }
    for (json, key, default) in SDR_FIELDS.iter().take(2) {
        if let Some(v) = changed(m, json, *default) {
            rule.push_str(&format!(",{key},{v}"));
        }
    }
    Some(rule)
}

/// The same rule for a Lua config (Hyprland 0.55+), where `keyword` is refused:
/// `eval hl.monitor({...})`. A field Hyprland rejects still applies the rule with its
/// defaults, so every value comes from `j/monitors`.
pub fn monitor_lua(m: &Value, hz: f32) -> Option<String> {
    let name = m["name"].as_str()?;
    let (w, h) = (m["width"].as_u64()?, m["height"].as_u64()?);
    let (x, y) = (m["x"].as_i64()?, m["y"].as_i64()?);
    let scale = m["scale"].as_f64()?;
    let transform = m["transform"].as_i64().unwrap_or(0);
    let mut lua = format!("hl.monitor({{ output = \"{name}\", mode = \"{w}x{h}@{hz:.2}\", position = \"{x}x{y}\", scale = {scale}");
    if transform != 0 {
        lua.push_str(&format!(", transform = {transform}"));
    }
    if ten_bit(m) {
        lua.push_str(", bitdepth = 10");
    }
    if let Some(cm) = colour_preset(m) {
        lua.push_str(&format!(", cm = \"{cm}\""));
    }
    for (json, key, default) in SDR_FIELDS {
        if let Some(v) = changed(m, json, default) {
            lua.push_str(&format!(", {key} = {v}"));
        }
    }
    lua.push_str(" })");
    Some(lua)
}

/// Changes only the refresh rate; refuses modes the compositor does not list and
/// verifies the result with a fresh `j/monitors`.
pub fn set_refresh(output: &str, hz: u32) -> Result<f32, String> {
    let mons = json("monitors").map_err(|e| e.to_string())?;
    let m = mons.as_array().into_iter().flatten().find(|m| m["name"] == output).ok_or("ekran bulunamadı")?;
    let state = outputs_from(&Value::Array(vec![m.clone()])).pop().ok_or("ekran okunamadı")?;
    let target = state.available_hz.iter().copied().find(|a| (a - hz as f32).abs() < 1.0).ok_or_else(|| format!("{hz} Hz bu çözünürlükte yok: {:?}", state.available_hz))?;
    let rule = monitor_rule(m, target).ok_or("monitör satırı oluşturulamadı")?;
    let mut reply = request(&format!("keyword monitor {rule}")).map_err(|e| e.to_string())?;
    if reply.trim() != "ok" {
        // Lua config: "keyword can't work with non-legacy parsers. Use eval."
        let lua = monitor_lua(m, target).ok_or("monitör satırı oluşturulamadı")?;
        reply = request(&format!("eval {lua}")).map_err(|e| e.to_string())?;
    }
    if reply.trim() != "ok" {
        return Err(format!("Hyprland: {}", reply.trim()));
    }
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(100));
        if let Ok(now) = outputs() {
            if let Some(o) = now.iter().find(|o| o.name == output) {
                if (o.refresh_hz - target).abs() < 1.0 {
                    return Ok(o.refresh_hz);
                }
            }
        }
    }
    Err("yeni yenileme hızı geri okunamadı".into())
}

/// One `.socket2.sock` event: `name>>data`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub name: String,
    pub data: String,
}

pub fn parse_event(line: &str) -> Option<Event> {
    let (name, data) = line.split_once(">>")?;
    Some(Event { name: name.to_owned(), data: data.to_owned() })
}

/// pid of a client window address (`0x...`) from `j/clients`.
pub fn pid_of(address: &str) -> Option<u32> {
    let want = if address.starts_with("0x") { address.to_owned() } else { format!("0x{address}") };
    json("clients").ok()?.as_array()?.iter().find(|c| c["address"] == want.as_str())?["pid"].as_u64().map(|p| p as u32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn mon() -> Value {
        json!({"name":"eDP-1","width":2560,"height":1600,"refreshRate":300.0,"x":0,"y":0,"scale":1.0,"transform":0,
               "availableModes":["2560x1600@60.00Hz","2560x1600@300.00Hz","2560x1600@240.00Hz","1920x1200@60.00Hz"]})
    }

    #[test]
    fn modes_are_read_at_runtime_for_current_resolution() {
        let o = outputs_from(&Value::Array(vec![mon()])).pop().unwrap();
        assert_eq!(o.available_hz, vec![60.0, 240.0, 300.0]);
        assert_eq!(o.refresh_hz, 300.0);
    }

    #[test]
    fn rule_keeps_position_scale_transform() {
        assert_eq!(monitor_rule(&mon(), 240.0).unwrap(), "eDP-1,2560x1600@240.00,0x0,1");
        let mut m = mon();
        m["x"] = json!(1920);
        m["scale"] = json!(1.25);
        m["transform"] = json!(1);
        assert_eq!(monitor_rule(&m, 60.0).unwrap(), "eDP-1,2560x1600@60.00,1920x0,1.25,transform,1");
    }

    #[test]
    fn lua_rule_keeps_position_scale_transform() {
        assert_eq!(monitor_lua(&mon(), 240.0).unwrap(), r#"hl.monitor({ output = "eDP-1", mode = "2560x1600@240.00", position = "0x0", scale = 1 })"#);
        let mut m = mon();
        m["x"] = json!(1920);
        m["scale"] = json!(1.25);
        m["transform"] = json!(1);
        assert_eq!(monitor_lua(&m, 60.0).unwrap(), r#"hl.monitor({ output = "eDP-1", mode = "2560x1600@60.00", position = "1920x0", scale = 1.25, transform = 1 })"#);
    }

    #[test]
    fn rules_keep_ten_bit_and_colour_settings() {
        let mut m = mon();
        m["currentFormat"] = json!("XBGR2101010");
        m["colorManagementPreset"] = json!("srgb");
        m["sdrBrightness"] = json!(1);
        m["sdrMinLuminance"] = json!(0.2);
        m["sdrMaxLuminance"] = json!(80);
        assert_eq!(monitor_rule(&m, 240.0).unwrap(), "eDP-1,2560x1600@240.00,0x0,1,bitdepth,10");
        assert_eq!(monitor_lua(&m, 240.0).unwrap(), r#"hl.monitor({ output = "eDP-1", mode = "2560x1600@240.00", position = "0x0", scale = 1, bitdepth = 10 })"#);
        m["colorManagementPreset"] = json!("wide");
        m["sdrBrightness"] = json!(1.2);
        assert!(monitor_rule(&m, 240.0).unwrap().ends_with(",bitdepth,10,cm,wide,sdrbrightness,1.2"));
        assert!(monitor_lua(&m, 240.0).unwrap().ends_with(r#", bitdepth = 10, cm = "wide", sdrbrightness = 1.2 })"#));
        m["currentFormat"] = json!("XRGB8888");
        assert!(!monitor_lua(&m, 240.0).unwrap().contains("bitdepth"));
    }

    #[test]
    fn events_parse() {
        assert_eq!(parse_event("openwindow>>55d1,2,steam_app_730,Counter-Strike 2").unwrap().name, "openwindow");
        assert!(parse_event("garbage").is_none());
        assert_eq!(parse_mode("2560x1600@239.96Hz"), Some((2560, 1600, 239.96)));
    }

    #[test]
    fn malformed_events() {
        // no separator
        assert!(parse_event("").is_none());
        assert!(parse_event(">").is_none());
        assert!(parse_event("openwindow>1").is_none());
        // empty data / empty name
        assert_eq!(parse_event("workspace>>"), Some(Event { name: "workspace".into(), data: String::new() }));
        assert_eq!(parse_event(">>x"), Some(Event { name: String::new(), data: "x".into() }));
        // data containing ">>" splits on the first one only
        assert_eq!(parse_event("activewindow>>a>>b>>c"), Some(Event { name: "activewindow".into(), data: "a>>b>>c".into() }));
        // lossy-decoded invalid UTF-8 still parses
        let line = String::from_utf8_lossy(b"title>>caf\xe9 \xff").into_owned();
        let ev = parse_event(&line).unwrap();
        assert_eq!(ev.name, "title");
        assert_eq!(ev.data, "caf\u{fffd} \u{fffd}");
    }
}

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use zbus::blocking::{Connection, Proxy};
use zbus::zvariant::OwnedValue;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MediaInfo {
    pub active: bool,
    pub player_name: String,
    pub status: String,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub art_url: String,
    pub length_us: i64,
    pub position_us: i64,
}

pub fn query_mpris_active() -> Option<MediaInfo> {
    let conn = Connection::session().ok()?;
    let dbus = Proxy::new(
        &conn,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
    )
    .ok()?;
    let names: Vec<String> = dbus.call("ListNames", &()).ok()?;
    let mut best: Option<MediaInfo> = None;

    for bus_name in names {
        if !bus_name.starts_with("org.mpris.MediaPlayer2.") {
            continue;
        }
        let Ok(props) = Proxy::new(
            &conn,
            bus_name.as_str(),
            "/org/mpris/MediaPlayer2",
            "org.freedesktop.DBus.Properties",
        ) else {
            continue;
        };

        let status: String = props
            .call::<_, _, OwnedValue>(
                "Get",
                &("org.mpris.MediaPlayer2.Player", "PlaybackStatus"),
            )
            .ok()
            .and_then(|v| String::try_from(v).ok())
            .unwrap_or_default();

        if status != "Playing" && best.is_some() {
            continue;
        }

        let meta_val: OwnedValue = props
            .call(
                "Get",
                &("org.mpris.MediaPlayer2.Player", "Metadata"),
            )
            .ok()?;
        let meta: HashMap<String, OwnedValue> = HashMap::try_from(meta_val).ok()?;

        let title = meta
            .get("xesam:title")
            .and_then(|v| String::try_from(v.clone()).ok())
            .unwrap_or_default();
        let album = meta
            .get("xesam:album")
            .and_then(|v| String::try_from(v.clone()).ok())
            .unwrap_or_default();
        let art_url = meta
            .get("mpris:artUrl")
            .and_then(|v| String::try_from(v.clone()).ok())
            .unwrap_or_default();
        let artist = meta
            .get("xesam:artist")
            .and_then(|v| Vec::<String>::try_from(v.clone()).ok())
            .map(|list| list.join(", "))
            .unwrap_or_default();
        let length_us = meta
            .get("mpris:length")
            .and_then(|v| i64::try_from(v.clone()).ok().or_else(|| u64::try_from(v.clone()).ok().map(|x| x as i64)))
            .unwrap_or(0);
        let position_us = props
            .call::<_, _, OwnedValue>(
                "Get",
                &("org.mpris.MediaPlayer2.Player", "Position"),
            )
            .ok()
            .and_then(|v| i64::try_from(v).ok())
            .unwrap_or(0);

        let info = MediaInfo {
            active: !title.is_empty() || status == "Playing",
            player_name: bus_name
                .strip_prefix("org.mpris.MediaPlayer2.")
                .unwrap_or(&bus_name)
                .to_string(),
            status: status.clone(),
            title,
            artist,
            album,
            art_url,
            length_us,
            position_us,
        };

        if status == "Playing" {
            return Some(info);
        }
        if best.is_none() {
            best = Some(info);
        }
    }

    best
}

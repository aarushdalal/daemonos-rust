use chrono::{DateTime, Duration as ChronoDuration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use omarchy_core::io::atomic_write_str;
use omarchy_core::paths;
use serde_json::{json, Value};
use std::fs;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

fn state_dir() -> PathBuf {
    paths::xdg_state_home().join("omarchy")
}

fn reminders_file() -> PathBuf {
    state_dir().join("reminders.json")
}

fn sound_file() -> PathBuf {
    paths::home_dir().join(".config/omarchy/plugins/daemon0.study-focus/sounds/reward.wav")
}

fn ensure_state_dir() {
    let dir = state_dir();
    let _ = fs::create_dir_all(&dir);
    let rf = reminders_file();
    if !rf.exists() {
        let _ = atomic_write_str(&rf, "[]\n");
    }
}

fn read_reminders() -> Vec<Value> {
    ensure_state_dir();
    fs::read_to_string(reminders_file())
        .ok()
        .and_then(|s| serde_json::from_str::<Value>(&s).ok())
        .and_then(|v| v.as_array().cloned())
        .unwrap_or_default()
}

fn write_reminders(data: &[Value]) {
    ensure_state_dir();
    if let Ok(mut txt) = serde_json::to_string_pretty(&Value::Array(data.to_vec())) {
        txt.push('\n');
        let _ = atomic_write_str(&reminders_file(), &txt);
    }
}

fn notify_refresh_indicator() {
    let _ = Command::new("omarchy-shell")
        .args(["-q", "omarchy.indicators", "refresh"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn play_alert_sound() {
    let sf = sound_file();
    if !sf.exists() {
        return;
    }
    if Command::new("pw-play")
        .arg(&sf)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .is_ok()
    {
        return;
    }
    let _ = Command::new("paplay")
        .arg(&sf)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn();
}

fn send_notification(headline: &str, description: &str, urgency: &str, sound: bool) {
    if sound {
        play_alert_sound();
    }
    let ok = Command::new("omarchy-notification-send")
        .args([
            "-g",
            "󰢌",
            "-u",
            urgency,
            headline,
            description,
            "--exec",
            "omarchy-reminder",
            "-i",
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !ok {
        let _ = Command::new("notify-send")
            .args(["-a", "Omarchy Reminder", "-i", "alarm", headline, description])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

fn open_interactive() {
    let _ = Command::new("omarchy-shell")
        .args(["shell", "toggle", "omarchy.reminders", "{}"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

pub fn format_due_string(target: NaiveDateTime, now: NaiveDateTime) -> String {
    let today = now.date();
    let tdate = target.date();
    if tdate == today {
        target.format("Today at %H:%M").to_string()
    } else if tdate == today + ChronoDuration::days(1) {
        target.format("Tomorrow at %H:%M").to_string()
    } else if (tdate - today).num_days() < 7 {
        target.format("%a at %H:%M").to_string()
    } else {
        target.format("%d %b at %H:%M").to_string()
    }
}

pub fn parse_due_time(time_str: &str, now: NaiveDateTime) -> (NaiveDateTime, String, String) {
    let clean = time_str.trim().to_ascii_lowercase();
    if clean.is_empty() {
        let target = now + ChronoDuration::minutes(30);
        let due = format_due_string(target, now);
        return (target, "30m".into(), due);
    }

    // +15m, 15m, 15 min, 15
    let no_plus = clean.strip_prefix('+').unwrap_or(&clean).trim();
    if !no_plus.contains(':') {
        for suffix in ["minutes", "mins", "min", "m", ""] {
            if let Some(num_part) = no_plus.strip_suffix(suffix)
                && let Ok(val) = num_part.trim().parse::<i64>()
                && (!suffix.is_empty() || no_plus.chars().all(|c| c.is_ascii_digit()))
            {
                let target = now + ChronoDuration::minutes(val);
                let due = format_due_string(target, now);
                return (target, format!("+{val}m"), due);
            }
        }
        for suffix in ["hours", "hrs", "hr", "h"] {
            if let Some(num_part) = no_plus.strip_suffix(suffix)
                && let Ok(val) = num_part.trim().parse::<f64>()
            {
                let secs = (val * 3600.0).round() as i64;
                let target = now + ChronoDuration::seconds(secs);
                let due = format_due_string(target, now);
                return (target, format!("+{val}h"), due);
            }
        }
        for suffix in ["days", "day", "d"] {
            if let Some(num_part) = no_plus.strip_suffix(suffix)
                && let Ok(val) = num_part.trim().parse::<i64>()
            {
                let target = now + ChronoDuration::days(val);
                let due = format_due_string(target, now);
                return (target, format!("+{val}d"), due);
            }
        }
    }

    let (is_tomorrow, is_today, rest) = if let Some(r) = clean.strip_prefix("tomorrow") {
        (true, false, r.trim())
    } else if let Some(r) = clean.strip_prefix("today") {
        (false, true, r.trim())
    } else {
        (false, false, clean.as_str())
    };

    if rest.is_empty() && is_tomorrow {
        let target = NaiveDateTime::new(
            now.date() + ChronoDuration::days(1),
            NaiveTime::from_hms_opt(9, 0, 0).unwrap(),
        );
        return (target, "09:00".into(), format_due_string(target, now));
    }

    // 14:30, 9:00, 9am, 9:30pm
    let (ampm, time_body) = if let Some(b) = rest.strip_suffix("pm") {
        (Some("pm"), b.trim())
    } else if let Some(b) = rest.strip_suffix("am") {
        (Some("am"), b.trim())
    } else {
        (None, rest)
    };
    let parsed_hm = if let Some((hs, ms)) = time_body.split_once(':') {
        hs.parse::<u32>().ok().zip(ms.parse::<u32>().ok())
    } else if ampm.is_some() {
        time_body.parse::<u32>().ok().map(|h| (h, 0))
    } else {
        None
    };
    if let Some((mut h, m)) = parsed_hm
        && h <= 23
        && m < 60
    {
        if ampm == Some("pm") && h < 12 {
            h += 12;
        } else if ampm == Some("am") && h == 12 {
            h = 0;
        }
        if let Some(nt) = NaiveTime::from_hms_opt(h, m, 0) {
            let mut base_date = now.date();
            if is_tomorrow {
                base_date += ChronoDuration::days(1);
            }
            let mut target = NaiveDateTime::new(base_date, nt);
            if !is_tomorrow && !is_today && target <= now {
                target += ChronoDuration::days(1);
            }
            let exact = format!("{h:02}:{m:02}");
            return (target, exact, format_due_string(target, now));
        }
    }

    for fmt in [
        "%Y-%m-%d %H:%M",
        "%Y-%m-%d %H:%M:%S",
        "%Y/%m/%d %H:%M",
        "%d-%m-%Y %H:%M",
    ] {
        if let Ok(dt) = NaiveDateTime::parse_from_str(rest, fmt) {
            return (
                dt,
                dt.format("%H:%M").to_string(),
                format_due_string(dt, now),
            );
        }
    }

    if let Ok(d) = NaiveDate::parse_from_str(rest, "%Y-%m-%d")
        && let Some(nt) = NaiveTime::from_hms_opt(9, 0, 0)
    {
        let dt = NaiveDateTime::new(d, nt);
        return (dt, "09:00".into(), format_due_string(dt, now));
    }

    let target = now + ChronoDuration::minutes(30);
    (target, "30m".into(), format_due_string(target, now))
}

fn schedule_systemd_timer(reminder_id: &str, target_ts: i64) {
    let now_ts = chrono::Local::now().timestamp();
    let delay = (target_ts - now_ts).max(1);
    let unit = format!("omarchy-reminder-{reminder_id}");
    let self_bin = paths::home_dir()
        .join(".local/bin/omarchy-reminder")
        .to_string_lossy()
        .into_owned();
    let _ = Command::new("systemd-run")
        .args([
            "--user",
            "--quiet",
            "--collect",
            &format!("--on-active={delay}s"),
            &format!("--unit={unit}"),
            &self_bin,
            "trigger",
            reminder_id,
        ])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn cancel_systemd_timer(reminder_id: &str) {
    let timer = format!("omarchy-reminder-{reminder_id}.timer");
    let svc = format!("omarchy-reminder-{reminder_id}.service");
    let _ = Command::new("systemctl")
        .args(["--user", "stop", &timer, &svc])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

fn format_trigger_body(item: &Value) -> String {
    let mut lines = Vec::new();
    if let Some(ptrs) = item.get("pointers").and_then(|v| v.as_array())
        && !ptrs.is_empty()
    {
        let done_cnt = ptrs
            .iter()
            .filter(|p| p.get("done").and_then(|v| v.as_bool()).unwrap_or(false))
            .count();
        lines.push(format!("Progress: {done_cnt}/{} steps completed", ptrs.len()));
        for p in ptrs.iter().take(4) {
            let chk = if p.get("done").and_then(|v| v.as_bool()).unwrap_or(false) {
                "[x]"
            } else {
                "[ ]"
            };
            lines.push(format!("{chk} {}", p.get("text").and_then(|v| v.as_str()).unwrap_or("")));
        }
        if ptrs.len() > 4 {
            lines.push(format!("... +{} more steps", ptrs.len() - 4));
        }
    }
    if let Some(notes) = item.get("notes").and_then(|v| v.as_str())
        && !notes.is_empty()
    {
        if !lines.is_empty() {
            lines.push(String::new());
        }
        lines.push(notes.to_string());
    }
    if lines.is_empty() {
        "Your reminder is due now. Click to open.".into()
    } else {
        lines.join("\n")
    }
}

fn add_reminder(
    title: &str,
    time_str: &str,
    pointers_raw: &[String],
    notes: &str,
    priority: &str,
    category: &str,
) {
    let now = Local::now().naive_local();
    let (target_dt, exact_str, due_str) = parse_due_time(time_str, now);
    let target_ts = Local
        .from_local_datetime(&target_dt)
        .single()
        .map(|d| d.timestamp())
        .unwrap_or_else(|| Local::now().timestamp() + 1800);

    let pointers: Vec<Value> = pointers_raw
        .iter()
        .enumerate()
        .filter(|(_, t)| !t.trim().is_empty())
        .map(|(i, t)| json!({ "id": format!("p_{}", i + 1), "text": t.trim(), "done": false }))
        .collect();

    let now_unix = Local::now().timestamp();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    let rid = format!("rem_{now_unix}_{:06x}", nanos & 0xff_ffff);
    let clean_title = if title.trim().is_empty() {
        "Reminder"
    } else {
        title.trim()
    };
    let clean_prio = if matches!(priority, "important" | "low") {
        priority
    } else {
        "normal"
    };
    let item = json!({
        "id": rid,
        "title": clean_title,
        "notes": notes.trim(),
        "pointers": pointers,
        "dueAt": target_ts,
        "dueTimeFormatted": due_str,
        "exactTimeStr": exact_str,
        "priority": clean_prio,
        "category": if category.is_empty() { "Tasks" } else { category },
        "status": "pending",
        "createdAt": now_unix,
        "completedAt": Value::Null,
        "snoozeUntil": Value::Null,
        "snoozeCount": 0,
    });

    let mut list = read_reminders();
    list.push(item.clone());
    write_reminders(&list);
    schedule_systemd_timer(&rid, target_ts);
    notify_refresh_indicator();

    let cnt = pointers_raw.len();
    let ptr_info = if cnt > 0 {
        format!(" with {cnt} pointer{}", if cnt == 1 { "" } else { "s" })
    } else {
        String::new()
    };
    send_notification(
        &format!("Reminder set: {clean_title}"),
        &format!("Due {due_str}{ptr_info}"),
        "low",
        false,
    );
}

fn status_summary() -> Value {
    let mut reminders = read_reminders();
    let now_dt = Local::now().naive_local();
    let now_ts = Local::now().timestamp();

    for r in &mut reminders {
        if let Some(due_at) = r.get("dueAt").and_then(|v| v.as_i64())
            && let Some(dt) = DateTime::from_timestamp(due_at, 0)
        {
            let local_dt = dt.with_timezone(&Local).naive_local();
            r["dueTimeFormatted"] = json!(format_due_string(local_dt, now_dt));
        }
    }

    let active: Vec<&Value> = reminders
        .iter()
        .filter(|r| {
            matches!(
                r.get("status").and_then(|v| v.as_str()),
                Some("pending" | "triggered" | "snoozed")
            )
        })
        .collect();
    let triggered: Vec<&&Value> = active
        .iter()
        .filter(|r| {
            let st = r.get("status").and_then(|v| v.as_str()).unwrap_or("");
            let due = r.get("dueAt").and_then(|v| v.as_i64()).unwrap_or(0);
            st == "triggered" || (st == "pending" && due <= now_ts)
        })
        .collect();
    let pending_cnt = active
        .iter()
        .filter(|r| {
            r.get("status").and_then(|v| v.as_str()) == Some("pending")
                && r.get("dueAt").and_then(|v| v.as_i64()).unwrap_or(0) > now_ts
        })
        .count();
    let completed_cnt = reminders
        .iter()
        .filter(|r| r.get("status").and_then(|v| v.as_str()) == Some("completed"))
        .count();

    let count = active.len();
    let has_triggered = !triggered.is_empty();
    let tooltip = if count == 0 {
        "Set Reminder".to_string()
    } else if has_triggered {
        format!(
            "{} reminder{} due!",
            triggered.len(),
            if triggered.len() == 1 { "" } else { "s" }
        )
    } else if count == 1 {
        let f = active[0];
        format!(
            "1 reminder: {} ({})",
            f.get("title").and_then(|v| v.as_str()).unwrap_or(""),
            f.get("dueTimeFormatted").and_then(|v| v.as_str()).unwrap_or("")
        )
    } else {
        format!("{count} reminders")
    };

    json!({
        "count": count,
        "active": count > 0,
        "hasTriggered": has_triggered,
        "triggeredCount": triggered.len(),
        "pendingCount": pending_cnt,
        "completedCount": completed_cnt,
        "totalCount": reminders.len(),
        "tooltip": tooltip,
        "reminders": reminders,
    })
}

pub fn run(args: &[String]) -> i32 {
    if args.is_empty() {
        open_interactive();
        return 0;
    }
    let a1 = args[0].as_str();
    match a1 {
        "-i" | "--interactive" | "open" => {
            open_interactive();
            0
        }
        "check" => {
            let now_ts = Local::now().timestamp();
            let mut list = read_reminders();
            let mut changed = false;
            let mut due_items = Vec::new();
            for item in &mut list {
                let st = item.get("status").and_then(|v| v.as_str()).unwrap_or("pending");
                let due = item.get("dueAt").and_then(|v| v.as_i64()).unwrap_or(0);
                let snz = item.get("snoozeUntil").and_then(|v| v.as_i64());
                let is_due = (st == "pending" && due <= now_ts)
                    || (st == "snoozed" && snz.is_some_and(|s| s <= now_ts));
                if is_due {
                    item["status"] = json!("triggered");
                    item["triggeredAt"] = json!(now_ts);
                    changed = true;
                    due_items.push(item.clone());
                }
            }
            if changed {
                write_reminders(&list);
                notify_refresh_indicator();
            }
            for item in due_items {
                let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("Reminder");
                let urg = if item.get("priority").and_then(|v| v.as_str()) == Some("important") {
                    "critical"
                } else {
                    "normal"
                };
                send_notification(&format!("Reminder: {title}"), &format_trigger_body(&item), urg, true);
            }
            0
        }
        "trigger" => {
            if let Some(id) = args.get(1) {
                let now_ts = Local::now().timestamp();
                let mut list = read_reminders();
                let mut found = None;
                for item in &mut list {
                    if item.get("id").and_then(|v| v.as_str()) == Some(id.as_str()) {
                        if item.get("status").and_then(|v| v.as_str()) != Some("completed") {
                            item["status"] = json!("triggered");
                            item["triggeredAt"] = json!(now_ts);
                            found = Some(item.clone());
                        }
                        break;
                    }
                }
                if let Some(item) = found {
                    write_reminders(&list);
                    notify_refresh_indicator();
                    let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("Reminder");
                    let urg = if item.get("priority").and_then(|v| v.as_str()) == Some("important") {
                        "critical"
                    } else {
                        "normal"
                    };
                    send_notification(&format!("Reminder: {title}"), &format_trigger_body(&item), urg, true);
                }
                0
            } else {
                run(&["check".into()])
            }
        }
        "show" => {
            let summary = status_summary();
            if args.get(1).is_some_and(|a| a == "-j" || a == "--json") {
                println!("{}", serde_json::to_string_pretty(&summary).unwrap_or_default());
            } else if summary["count"].as_u64().unwrap_or(0) == 0 {
                send_notification("Upcoming reminders", "No outstanding reminders", "low", false);
            } else if let Some(rems) = summary["reminders"].as_array() {
                let lines: Vec<String> = rems
                    .iter()
                    .filter(|r| {
                        matches!(
                            r.get("status").and_then(|v| v.as_str()),
                            Some("pending" | "triggered" | "snoozed")
                        )
                    })
                    .take(8)
                    .map(|r| {
                        format!(
                            "• {} ({})",
                            r.get("title").and_then(|v| v.as_str()).unwrap_or(""),
                            r.get("dueTimeFormatted").and_then(|v| v.as_str()).unwrap_or("")
                        )
                    })
                    .collect();
                send_notification("Upcoming reminders", &lines.join("\n"), "low", false);
            }
            0
        }
        "list" => {
            let is_json = args.iter().any(|a| a == "-j" || a == "--json");
            let show_all = args.iter().any(|a| a == "--all");
            let summary = status_summary();
            let mut rems = summary["reminders"].as_array().cloned().unwrap_or_default();
            if !show_all {
                rems.retain(|r| r.get("status").and_then(|v| v.as_str()) != Some("completed"));
            }
            if is_json {
                println!("{}", serde_json::to_string_pretty(&rems).unwrap_or_default());
            } else if rems.is_empty() {
                println!("No reminders found.");
            } else {
                for r in &rems {
                    let st = r.get("status").and_then(|v| v.as_str()).unwrap_or("pending");
                    let icon = match st {
                        "triggered" => "󰀦",
                        "completed" => "󰄵",
                        _ => "󱅫",
                    };
                    let star = if r.get("priority").and_then(|v| v.as_str()) == Some("important") {
                        "[Important] "
                    } else {
                        ""
                    };
                    println!(
                        "[{icon}] {star}{} ({}) - id: {}",
                        r.get("title").and_then(|v| v.as_str()).unwrap_or(""),
                        r.get("dueTimeFormatted").and_then(|v| v.as_str()).unwrap_or(""),
                        r.get("id").and_then(|v| v.as_str()).unwrap_or("")
                    );
                }
            }
            0
        }
        "complete" | "done" => {
            let Some(id) = args.get(1) else {
                eprintln!("Usage: omarchy-reminder complete <id>");
                return 1;
            };
            let mut list = read_reminders();
            let mut found_title = None;
            for item in &mut list {
                if item.get("id").and_then(|v| v.as_str()) == Some(id.as_str()) {
                    item["status"] = json!("completed");
                    item["completedAt"] = json!(Local::now().timestamp());
                    found_title = item.get("title").and_then(|v| v.as_str()).map(ToString::to_string);
                    break;
                }
            }
            if let Some(title) = found_title {
                write_reminders(&list);
                cancel_systemd_timer(id);
                notify_refresh_indicator();
                println!("Completed reminder: {title}");
            } else {
                eprintln!("Reminder {id} not found");
            }
            0
        }
        "uncomplete" | "restore" => {
            let Some(id) = args.get(1) else {
                eprintln!("Usage: omarchy-reminder uncomplete <id>");
                return 1;
            };
            let now_ts = Local::now().timestamp();
            let mut list = read_reminders();
            let mut found = None;
            for item in &mut list {
                if item.get("id").and_then(|v| v.as_str()) == Some(id.as_str()) {
                    let due = item.get("dueAt").and_then(|v| v.as_i64()).unwrap_or(0);
                    let st = if due <= now_ts { "triggered" } else { "pending" };
                    item["status"] = json!(st);
                    item["completedAt"] = Value::Null;
                    found = Some((
                        item.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string(),
                        st == "pending",
                        due,
                    ));
                    break;
                }
            }
            if let Some((title, pending, due)) = found {
                write_reminders(&list);
                if pending {
                    schedule_systemd_timer(id, due);
                }
                notify_refresh_indicator();
                println!("Restored reminder: {title}");
            }
            0
        }
        "snooze" => {
            let Some(id) = args.get(1) else {
                eprintln!("Usage: omarchy-reminder snooze <id> [minutes]");
                return 1;
            };
            let mins = args.get(2).and_then(|s| s.parse::<i64>().ok()).unwrap_or(15);
            let now_ts = Local::now().timestamp();
            let new_ts = now_ts + mins * 60;
            let now_dt = Local::now().naive_local();
            let target_dt = DateTime::from_timestamp(new_ts, 0)
                .map(|d| d.with_timezone(&Local).naive_local())
                .unwrap_or(now_dt);
            let mut list = read_reminders();
            let mut found_title = None;
            for item in &mut list {
                if item.get("id").and_then(|v| v.as_str()) == Some(id.as_str()) {
                    item["status"] = json!("snoozed");
                    item["snoozeUntil"] = json!(new_ts);
                    let sc = item.get("snoozeCount").and_then(|v| v.as_i64()).unwrap_or(0) + 1;
                    item["snoozeCount"] = json!(sc);
                    item["dueTimeFormatted"] = json!(format_due_string(target_dt, now_dt));
                    found_title = item.get("title").and_then(|v| v.as_str()).map(ToString::to_string);
                    break;
                }
            }
            if let Some(title) = found_title {
                write_reminders(&list);
                cancel_systemd_timer(id);
                schedule_systemd_timer(id, new_ts);
                notify_refresh_indicator();
                send_notification(
                    &format!("Snoozed: {title}"),
                    &format!("Reminder snoozed for {mins} minutes (until {})", target_dt.format("%H:%M")),
                    "low",
                    false,
                );
                println!("Snoozed reminder for {mins}m");
            }
            0
        }
        "toggle-pointer" | "check-pointer" => {
            let (Some(rid), Some(pid)) = (args.get(1), args.get(2)) else {
                eprintln!("Usage: omarchy-reminder toggle-pointer <reminder_id> <pointer_id_or_index>");
                return 1;
            };
            let mut list = read_reminders();
            for item in &mut list {
                if item.get("id").and_then(|v| v.as_str()) == Some(rid.as_str())
                    && let Some(ptrs) = item.get_mut("pointers").and_then(|v| v.as_array_mut())
                {
                    for (idx, p) in ptrs.iter_mut().enumerate() {
                        let p_id = p.get("id").and_then(|v| v.as_str()).unwrap_or("");
                        if p_id == pid.as_str() || idx.to_string() == *pid {
                            let done = !p.get("done").and_then(|v| v.as_bool()).unwrap_or(false);
                            p["done"] = json!(done);
                            let ptxt = p.get("text").and_then(|v| v.as_str()).unwrap_or("").to_string();
                            write_reminders(&list);
                            notify_refresh_indicator();
                            println!(
                                "Toggled pointer: {ptxt} -> {}",
                                if done { "done" } else { "pending" }
                            );
                            return 0;
                        }
                    }
                }
            }
            eprintln!("Pointer {pid} not found in {rid}");
            0
        }
        "add-pointer" => {
            if args.len() < 3 {
                eprintln!("Usage: omarchy-reminder add-pointer <reminder_id> <text>");
                return 1;
            }
            let rid = &args[1];
            let text = args[2..].join(" ");
            if !text.trim().is_empty() {
                let mut list = read_reminders();
                for item in &mut list {
                    if item.get("id").and_then(|v| v.as_str()) == Some(rid.as_str()) {
                        let len = item
                            .get("pointers")
                            .and_then(|v| v.as_array())
                            .map(|a| a.len())
                            .unwrap_or(0);
                        let nid = format!("p_{}_{:04x}", len + 1, Local::now().timestamp() & 0xffff);
                        let new_ptr = json!({ "id": nid, "text": text.trim(), "done": false });
                        if let Some(arr) = item.get_mut("pointers").and_then(|v| v.as_array_mut()) {
                            arr.push(new_ptr);
                        } else {
                            item["pointers"] = json!([new_ptr]);
                        }
                        let title = item.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
                        write_reminders(&list);
                        notify_refresh_indicator();
                        println!("Added pointer to {title}: {}", text.trim());
                        return 0;
                    }
                }
            }
            0
        }
        "delete-pointer" => {
            let (Some(rid), Some(pid)) = (args.get(1), args.get(2)) else {
                return 1;
            };
            let mut list = read_reminders();
            for item in &mut list {
                if item.get("id").and_then(|v| v.as_str()) == Some(rid.as_str())
                    && let Some(ptrs) = item.get_mut("pointers").and_then(|v| v.as_array_mut())
                {
                    let mut idx = 0usize;
                    ptrs.retain(|p| {
                        let p_id = p.get("id").and_then(|v| v.as_str()).unwrap_or("");
                        let match_it = p_id == pid.as_str() || idx.to_string() == *pid;
                        idx += 1;
                        !match_it
                    });
                    write_reminders(&list);
                    notify_refresh_indicator();
                    return 0;
                }
            }
            0
        }
        "delete" | "rm" => {
            let Some(id) = args.get(1) else {
                return 1;
            };
            let mut list = read_reminders();
            let before = list.len();
            list.retain(|r| r.get("id").and_then(|v| v.as_str()) != Some(id.as_str()));
            if list.len() != before {
                write_reminders(&list);
                cancel_systemd_timer(id);
                notify_refresh_indicator();
                println!("Deleted reminder {id}");
            }
            0
        }
        "clear" => {
            let all = args.iter().any(|a| a == "--all" || a == "-a");
            let mut list = read_reminders();
            if all {
                for r in &list {
                    if let Some(id) = r.get("id").and_then(|v| v.as_str()) {
                        cancel_systemd_timer(id);
                    }
                }
                write_reminders(&[]);
                notify_refresh_indicator();
                send_notification("All reminders cleared", "", "low", false);
                println!("Cleared all reminders");
            } else {
                list.retain(|r| r.get("status").and_then(|v| v.as_str()) != Some("completed"));
                write_reminders(&list);
                notify_refresh_indicator();
                send_notification("Completed reminders cleared", "", "low", false);
                println!("Cleared completed reminders");
            }
            0
        }
        "sync-timers" => {
            let list = read_reminders();
            let now_ts = Local::now().timestamp();
            for r in &list {
                let Some(id) = r.get("id").and_then(|v| v.as_str()) else {
                    continue;
                };
                match r.get("status").and_then(|v| v.as_str()) {
                    Some("pending") => {
                        if let Some(due) = r.get("dueAt").and_then(|v| v.as_i64())
                            && due > now_ts
                        {
                            schedule_systemd_timer(id, due);
                        }
                    }
                    Some("snoozed") => {
                        if let Some(snz) = r.get("snoozeUntil").and_then(|v| v.as_i64())
                            && snz > now_ts
                        {
                            schedule_systemd_timer(id, snz);
                        }
                    }
                    _ => {}
                }
            }
            0
        }
        "add" => {
            let mut title_parts = Vec::new();
            let mut time_str = "30m".to_string();
            let mut pointers = Vec::new();
            let mut notes = String::new();
            let mut priority = "normal".to_string();
            let mut category = "Tasks".to_string();

            let mut i = 1;
            while i < args.len() {
                match args[i].as_str() {
                    "--time" | "-t" if i + 1 < args.len() => {
                        time_str = args[i + 1].clone();
                        i += 2;
                    }
                    "--pointers" | "-p" if i + 1 < args.len() => {
                        for p in args[i + 1].split([',', ';', '\n']) {
                            if !p.trim().is_empty() {
                                pointers.push(p.trim().to_string());
                            }
                        }
                        i += 2;
                    }
                    "--pointer" if i + 1 < args.len() => {
                        pointers.push(args[i + 1].clone());
                        i += 2;
                    }
                    "--notes" | "-n" if i + 1 < args.len() => {
                        notes = args[i + 1].clone();
                        i += 2;
                    }
                    "--priority" if i + 1 < args.len() => {
                        priority = args[i + 1].clone();
                        i += 2;
                    }
                    "--category" | "-c" if i + 1 < args.len() => {
                        category = args[i + 1].clone();
                        i += 2;
                    }
                    other => {
                        title_parts.push(other.to_string());
                        i += 1;
                    }
                }
            }
            let title = if title_parts.is_empty() {
                "Reminder".to_string()
            } else {
                title_parts.join(" ")
            };
            add_reminder(&title, &time_str, &pointers, &notes, &priority, &category);
            0
        }
        other if other.chars().all(|c| c.is_ascii_digit()) => {
            let mins = other;
            let msg = if args.len() > 1 {
                args[1..].join(" ")
            } else {
                format!("Your {mins} minutes are up")
            };
            add_reminder(&msg, &format!("{mins}m"), &[], "", "normal", "Tasks");
            0
        }
        _ => {
            let title = args.join(" ");
            add_reminder(&title, "30m", &[], "", "normal", "Tasks");
            0
        }
    }
}

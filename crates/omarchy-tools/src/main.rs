mod backup_check;
mod cloud_sync;
mod lock_aurora;
mod lock_prepare;
mod reminder;
mod study_focus;

use std::path::Path;
use std::process::ExitCode;

fn main() -> ExitCode {
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let raw_args: Vec<String> = std::env::args().collect();
    let argv0 = raw_args
        .first()
        .and_then(|s| Path::new(s).file_name())
        .and_then(|s| s.to_str())
        .unwrap_or("omarchy-tools");

    let mut rest = if raw_args.len() > 1 {
        raw_args[1..].to_vec()
    } else {
        Vec::new()
    };

    let dispatch = if rest.first().map(String::as_str) == Some("--multicall") && rest.len() >= 2 {
        let n = rest[1].clone();
        rest.drain(..2);
        n
    } else {
        argv0.to_string()
    };

    let code = match dispatch.as_str() {
        "omarchy-lock-prepare" => lock_prepare::run(&rest),
        "omarchy-lock-gen-aurora" => lock_aurora::run(&rest),
        "daemonos-backup-check" => backup_check::run(&rest),
        "omarchy-reminder" => reminder::run(&rest),
        "omarchy-cloud-sync" => cloud_sync::run(&rest),
        "omarchy-study-focus" => study_focus::run(&rest),
        _ => {
            eprintln!(
                "omarchy-tools multicall binary. Invoke via symlink or --multicall <tool>:\n  \
                 omarchy-lock-prepare | omarchy-lock-gen-aurora | daemonos-backup-check | \
                 omarchy-reminder | omarchy-cloud-sync | omarchy-study-focus"
            );
            2
        }
    };

    ExitCode::from((code & 0xff) as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDateTime;

    #[test]
    fn lock_palette_meets_contrast_targets() {
        let mut tbl = toml::map::Map::new();
        tbl.insert("background".into(), toml::Value::String("#101315".into()));
        tbl.insert("foreground".into(), toml::Value::String("#eeeeee".into()));
        tbl.insert("accent".into(), toml::Value::String("#333333".into()));
        let pal = lock_prepare::compute_lock_palette(&tbl);
        assert!(lock_prepare::contrast_ratio(&pal["text"], &pal["surface"]) >= 7.0);
        assert!(lock_prepare::contrast_ratio(&pal["accent"], &pal["surface"]) >= 4.5);
    }

    #[test]
    fn aurora_renderer_and_due_time_parser() {
        let img = lock_aurora::render_aurora_frame(
            0,
            24,
            160,
            90,
            (0.05, 0.02, 0.09),
            &[(0.4, 0.1, 0.5), (0.1, 0.3, 0.4), (0.2, 0.1, 0.3), (0.2, 0.1, 0.3), (0.2, 0.1, 0.3)],
        )
        .unwrap();
        assert_eq!(img.dimensions(), (160, 90));

        let now = NaiveDateTime::parse_from_str("2026-12-07 10:00:00", "%Y-%m-%d %H:%M:%S").unwrap();
        let (t1, ex1, _) = reminder::parse_due_time("15m", now);
        assert_eq!(ex1, "+15m");
        assert_eq!(t1.format("%H:%M").to_string(), "10:15");

        let (t2, ex2, _) = reminder::parse_due_time("tomorrow 9am", now);
        assert_eq!(ex2, "09:00");
        assert_eq!(t2.format("%Y-%m-%d %H:%M").to_string(), "2026-12-08 09:00");

        assert!(backup_check::glob_match_ci("*client_secret*.json", "My_CLIENT_SECRET_1.json"));
    }
}

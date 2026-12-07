mod diff_engine;
mod discovery;
mod experiment;
mod restore;
mod storage;

use crate::diff_engine::{compare_snapshots, diff_file};
use crate::discovery::discover_all_configs;
use crate::experiment::{
    get_experiment_status, keep_experiment, revert_experiment, start_experiment,
};
use crate::restore::{create_emergency_snapshot, restore_snapshot};
use crate::storage::{
    create_snapshot, default_paths, delete_snapshot, get_latest_snapshot, get_settings,
    get_snapshot, load_index, run_gc, update_snapshot_pinned, verify_integrity,
};
use clap::{Parser, Subcommand, ValueEnum};
use serde_json::Value;
use std::io::Write;
use std::process::{Command, ExitCode};

#[derive(Parser)]
#[command(
    name = "omarchy-config-timemachine",
    about = "Omarchy Config Time Machine & Safe Experiment Environment"
)]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// List snapshots
    List {
        #[arg(long)]
        json: bool,
        #[arg(long)]
        tag: Option<String>,
        #[arg(short, long)]
        search: Option<String>,
    },
    /// Create a configuration snapshot
    Snapshot {
        name: Vec<String>,
        #[arg(long, default_value = "manual")]
        trigger: String,
        #[arg(long)]
        tag: Option<String>,
        #[arg(long)]
        note: Option<String>,
        #[arg(long)]
        no_screenshot: bool,
        #[arg(long)]
        json: bool,
    },
    /// Create an emergency safe point immediately
    Emergency {
        name: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// Safely restore configuration from a snapshot
    Restore {
        snapshot_id: String,
        #[arg(long)]
        file: Option<String>,
        #[arg(long)]
        category: Option<String>,
        #[arg(short, long)]
        yes: bool,
        #[arg(long)]
        json: bool,
    },
    /// Compare snapshots or inspect differences
    Diff {
        snapshot_a: Option<String>,
        snapshot_b: Option<String>,
        #[arg(long)]
        file: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Manage Safe Experiment Mode
    Experiment {
        #[arg(value_enum)]
        action: ExpAction,
        name: Vec<String>,
        #[arg(long)]
        json: bool,
    },
    /// Verify repository and snapshot integrity
    Verify {
        #[arg(long)]
        json: bool,
    },
    /// Garbage collect orphaned CAS blobs
    Clean {
        #[arg(long)]
        json: bool,
    },
    /// Pin a snapshot to protect it from cleanup
    Pin { snapshot_id: String },
    /// Unpin a snapshot
    Unpin { snapshot_id: String },
    /// Delete a snapshot
    Delete { snapshot_id: String },
    /// List all tracked configuration files
    Configs {
        #[arg(long)]
        category: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Open or toggle the graphical Quickshell UI
    Ui,
}

#[derive(Clone, Copy, ValueEnum)]
enum ExpAction {
    Start,
    Status,
    Keep,
    Revert,
}

fn format_size(sz: u64) -> String {
    if sz < 1024 {
        format!("{sz} B")
    } else if sz < 1024 * 1024 {
        format!("{:.1} KB", sz as f64 / 1024.0)
    } else if sz < 1024 * 1024 * 1024 {
        format!("{:.1} MB", sz as f64 / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB", sz as f64 / (1024.0 * 1024.0 * 1024.0))
    }
}

fn print_json(val: &Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(val).unwrap_or_else(|_| val.to_string())
    );
}

fn main() -> ExitCode {
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let cli = Cli::parse();
    let Some(cmd) = cli.command else {
        let _ = Command::new(std::env::current_exe().unwrap_or_else(|_| "omarchy-config-timemachine".into()))
            .arg("--help")
            .status();
        return ExitCode::SUCCESS;
    };

    let p = default_paths();

    match cmd {
        Commands::List { json, tag, search } => {
            let mut index = load_index(&p);
            if let Some(q) = search {
                let ql = q.to_ascii_lowercase();
                index.retain(|s| {
                    let tags = s
                        .get("tags")
                        .and_then(|t| t.as_array())
                        .map(|a| a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" "))
                        .unwrap_or_default();
                    let hay = format!(
                        "{} {} {} {} {}",
                        s.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                        s.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                        s.get("description").and_then(|v| v.as_str()).unwrap_or(""),
                        s.get("theme").and_then(|v| v.as_str()).unwrap_or(""),
                        tags
                    )
                    .to_ascii_lowercase();
                    if hay.contains(&ql) {
                        return true;
                    }
                    if let Some(id) = s.get("id").and_then(|v| v.as_str())
                        && let Some(snap) = get_snapshot(&p, id)
                        && let Some(files) = snap.get("files").and_then(|v| v.as_object())
                    {
                        return files.keys().any(|f| f.to_ascii_lowercase().contains(&ql));
                    }
                    false
                });
            }
            if let Some(t) = tag {
                let tl = t.to_ascii_lowercase();
                index.retain(|s| {
                    s.get("tags")
                        .and_then(|v| v.as_array())
                        .is_some_and(|a| a.iter().any(|x| x.as_str().is_some_and(|xs| xs.to_ascii_lowercase() == tl)))
                });
            }
            if json {
                print_json(&Value::Array(index));
                return ExitCode::SUCCESS;
            }
            if index.is_empty() {
                println!("No snapshots found.");
                return ExitCode::SUCCESS;
            }
            println!(
                "{:<28} {:<14} {:<6} {:<9} {:<14} NAME",
                "ID", "TRIGGER", "FILES", "SIZE", "THEME"
            );
            println!("{}", "-".repeat(96));
            for s in &index {
                let pin = if s.get("pinned").and_then(|v| v.as_bool()).unwrap_or(false) {
                    "★ "
                } else {
                    "  "
                };
                let id = s.get("id").and_then(|v| v.as_str()).unwrap_or("");
                let trig: String = s.get("trigger").and_then(|v| v.as_str()).unwrap_or("manual").chars().take(13).collect();
                let fcnt = s.get("fileCount").and_then(|v| v.as_u64()).unwrap_or(0);
                let sz = format_size(s.get("totalSize").and_then(|v| v.as_u64()).unwrap_or(0));
                let theme: String = s.get("theme").and_then(|v| v.as_str()).unwrap_or("").chars().take(13).collect();
                let name: String = s.get("name").and_then(|v| v.as_str()).unwrap_or("").chars().take(35).collect();
                println!("{pin}{id:<26} {trig:<14} {fcnt:<6} {sz:<9} {theme:<14} {name}");
            }
            println!("\nTotal: {} snapshot(s)", index.len());
            ExitCode::SUCCESS
        }
        Commands::Snapshot { name, trigger, tag, note, no_screenshot, json } => {
            let joined = name.join(" ");
            let name_opt = if joined.trim().is_empty() { None } else { Some(joined.as_str()) };
            let tags: Vec<String> = tag
                .unwrap_or_default()
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            if !json {
                if let Some(n) = name_opt {
                    println!("Creating snapshot {n}...");
                } else {
                    println!("Creating snapshot...");
                }
            }
            match create_snapshot(&p, name_opt, &trigger, &tags, note.as_deref().unwrap_or(""), no_screenshot) {
                Ok(snap) => {
                    if json {
                        print_json(&snap);
                    } else {
                        println!("✓ Snapshot created: {}", snap["id"].as_str().unwrap_or(""));
                        println!("  Name:        {}", snap["name"].as_str().unwrap_or(""));
                        println!("  Description: {}", snap["description"].as_str().unwrap_or(""));
                        println!(
                            "  Files:       {} tracked ({} changed)",
                            snap["fileCount"].as_u64().unwrap_or(0),
                            snap["changedFilesCount"].as_u64().unwrap_or(0)
                        );
                        println!(
                            "  Total size:  {} ({} stored)",
                            format_size(snap["totalSize"].as_u64().unwrap_or(0)),
                            format_size(snap["storageSize"].as_u64().unwrap_or(0))
                        );
                        if let Some(th) = snap.get("thumbnail").and_then(|v| v.as_str()) {
                            println!("  Thumbnail:   {th}");
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Error creating snapshot: {e}");
                    ExitCode::from(1)
                }
            }
        }
        Commands::Emergency { name, json } => {
            let reason = if name.is_empty() {
                "Manual Emergency Point".to_string()
            } else {
                name.join(" ")
            };
            match create_emergency_snapshot(&p, &reason) {
                Ok(snap) => {
                    if json {
                        print_json(&snap);
                    } else {
                        println!(
                            "✓ Emergency snapshot created: {} ({})",
                            snap["id"].as_str().unwrap_or(""),
                            snap["name"].as_str().unwrap_or("")
                        );
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("Error: {e}");
                    ExitCode::from(1)
                }
            }
        }
        Commands::Restore { snapshot_id, file, category, yes, json } => {
            let Some(snap) = get_snapshot(&p, &snapshot_id) else {
                eprintln!("Error: Snapshot {snapshot_id} not found.");
                return ExitCode::from(1);
            };
            if !yes && !json {
                println!("About to restore from: {} ({snapshot_id})", snap["name"].as_str().unwrap_or(""));
                if let Some(ref f) = file {
                    println!("Target file: {f}");
                } else if let Some(ref c) = category {
                    println!("Target category: {c}");
                } else {
                    println!("Restoring all {} files!", snap["fileCount"].as_u64().unwrap_or(0));
                }
                println!("Note: An Emergency Snapshot of the current state will be created automatically before restoring.");
                print!("Proceed with restore? [y/N]: ");
                let _ = std::io::stdout().flush();
                let mut reply = String::new();
                let _ = std::io::stdin().read_line(&mut reply);
                let low = reply.trim().to_ascii_lowercase();
                if low != "y" && low != "yes" {
                    println!("Restoration cancelled.");
                    return ExitCode::SUCCESS;
                }
            }
            let res = restore_snapshot(&p, &snapshot_id, file.as_deref(), category.as_deref());
            let ok = res["success"].as_bool().unwrap_or(false);
            if json {
                print_json(&res);
                return if ok { ExitCode::SUCCESS } else { ExitCode::from(1) };
            }
            if ok {
                println!(
                    "✓ Successfully restored {} file(s) from {snapshot_id}!",
                    res["totalRestored"].as_u64().unwrap_or(0)
                );
                println!("  Emergency backup saved as: {}", res["emergencySnapshotId"].as_str().unwrap_or(""));
                ExitCode::SUCCESS
            } else {
                eprintln!(
                    "✗ Restoration encountered errors: {}",
                    res.get("error").and_then(|v| v.as_str()).unwrap_or("Partial failure")
                );
                ExitCode::from(1)
            }
        }
        Commands::Diff { snapshot_a, snapshot_b, file, json } => {
            let Some(snap_a) = snapshot_a
                .as_deref()
                .and_then(|id| get_snapshot(&p, id))
                .or_else(|| get_latest_snapshot(&p))
            else {
                eprintln!("Error: Snapshot A not found.");
                return ExitCode::from(1);
            };
            let snap_b = snapshot_b.as_deref().and_then(|id| get_snapshot(&p, id));
            if let Some(f) = file {
                let res = diff_file(&p, &f, Some(&snap_a), snap_b.as_ref());
                if json {
                    print_json(&res);
                } else if !res["hasDiff"].as_bool().unwrap_or(false) {
                    println!("File {f} is identical.");
                } else {
                    println!("{}", res["rawText"].as_str().unwrap_or(""));
                }
                return ExitCode::SUCCESS;
            }
            let cmp = compare_snapshots(&p, Some(&snap_a), snap_b.as_ref());
            if json {
                print_json(&cmp);
                return ExitCode::SUCCESS;
            }
            let summary = &cmp["summary"];
            println!(
                "Comparison: {} vs {}",
                snap_a["name"].as_str().unwrap_or(""),
                snap_b.as_ref().and_then(|s| s["name"].as_str()).unwrap_or("Live Disk")
            );
            println!(
                "Modified: {} | Added: {} | Deleted: {} | Total changes: {}",
                summary["modified"].as_u64().unwrap_or(0),
                summary["added"].as_u64().unwrap_or(0),
                summary["deleted"].as_u64().unwrap_or(0),
                summary["total"].as_u64().unwrap_or(0)
            );
            println!("{}", "-".repeat(80));
            if let Some(list) = cmp["filesChanged"].as_array() {
                for f in list {
                    let st = f["status"].as_str().unwrap_or("");
                    let prefix = match st {
                        "modified" => "~",
                        "added" => "+",
                        _ => "-",
                    };
                    println!(
                        "  {prefix} [{}] {}",
                        f["category"].as_str().unwrap_or(""),
                        f["file"].as_str().unwrap_or("")
                    );
                }
            }
            ExitCode::SUCCESS
        }
        Commands::Experiment { action, name, json } => {
            let joined = name.join(" ");
            let name_opt = if joined.trim().is_empty() { None } else { Some(joined.as_str()) };
            match action {
                ExpAction::Start => {
                    let res = start_experiment(&p, name_opt);
                    let ok = res["success"].as_bool().unwrap_or(false);
                    if json {
                        print_json(&res);
                    } else if ok {
                        println!("✓ Experiment started: '{}'", res["state"]["name"].as_str().unwrap_or(""));
                        println!("  Baseline snapshot: {}", res["state"]["baseSnapshotId"].as_str().unwrap_or(""));
                        println!("  You can now safely modify your configuration.");
                        println!("  Run 'omarchy-config-timemachine experiment status' to see changes.");
                        println!("  Run 'omarchy-config-timemachine experiment revert' to undo everything.");
                    } else {
                        eprintln!("Error: {}", res["error"].as_str().unwrap_or(""));
                        return ExitCode::from(1);
                    }
                    ExitCode::SUCCESS
                }
                ExpAction::Status => {
                    let st = get_experiment_status(&p);
                    if json {
                        print_json(&st);
                    } else if !st["active"].as_bool().unwrap_or(false) {
                        println!("No experiment is currently active.");
                    } else {
                        let dur = st["durationSeconds"].as_i64().unwrap_or(0);
                        println!(
                            "⚗ Active Experiment: '{}' (running for {}m {}s)",
                            st["name"].as_str().unwrap_or(""),
                            dur / 60,
                            dur % 60
                        );
                        println!("  Baseline snapshot: {}", st["baseSnapshotId"].as_str().unwrap_or(""));
                        let sum = &st["summary"];
                        println!(
                            "  Live changes: {} modified, {} added, {} deleted",
                            sum["modified"].as_u64().unwrap_or(0),
                            sum["added"].as_u64().unwrap_or(0),
                            sum["deleted"].as_u64().unwrap_or(0)
                        );
                    }
                    ExitCode::SUCCESS
                }
                ExpAction::Keep => {
                    let res = keep_experiment(&p, name_opt);
                    let ok = res["success"].as_bool().unwrap_or(false);
                    if json {
                        print_json(&res);
                    } else if ok {
                        println!("✓ Experiment changes kept! Saved snapshot: {}", res["snapshotId"].as_str().unwrap_or(""));
                    } else {
                        eprintln!("Error: {}", res["error"].as_str().unwrap_or(""));
                        return ExitCode::from(1);
                    }
                    ExitCode::SUCCESS
                }
                ExpAction::Revert => {
                    let res = revert_experiment(&p);
                    let ok = res["success"].as_bool().unwrap_or(false);
                    if json {
                        print_json(&res);
                    } else if ok {
                        println!("✓ Successfully reverted experiment back to baseline!");
                        println!("  Emergency backup of experiment state saved: {}", res["emergencySnapshotId"].as_str().unwrap_or(""));
                    } else {
                        eprintln!("Error reverting experiment: {}", res["error"].as_str().unwrap_or(""));
                        return ExitCode::from(1);
                    }
                    ExitCode::SUCCESS
                }
            }
        }
        Commands::Verify { json } => {
            if !json {
                println!("Verifying snapshot and CAS object integrity...");
            }
            let rep = verify_integrity(&p);
            let ok = rep["healthy"].as_bool().unwrap_or(false);
            if json {
                print_json(&rep);
                return if ok { ExitCode::SUCCESS } else { ExitCode::from(1) };
            }
            if ok {
                println!("✓ Repository integrity verified clean!");
                println!("  Snapshots checked: {}", rep["snapshots_checked"].as_u64().unwrap_or(0));
                println!("  Files checked:     {}", rep["files_checked"].as_u64().unwrap_or(0));
                println!("  Objects valid:     {}", rep["verified_valid"].as_u64().unwrap_or(0));
                ExitCode::SUCCESS
            } else {
                eprintln!("✗ Integrity issues found!");
                ExitCode::from(1)
            }
        }
        Commands::Clean { json } => {
            let res = run_gc(&p);
            if json {
                print_json(&res);
            } else {
                println!("✓ Garbage collection complete.");
                println!("  Orphaned objects deleted: {}", res["orphaned_deleted"].as_u64().unwrap_or(0));
                println!("  Space reclaimed:          {}", format_size(res["bytes_reclaimed"].as_u64().unwrap_or(0)));
                println!(
                    "  Active objects in CAS:    {} ({})",
                    res["total_objects"].as_u64().unwrap_or(0),
                    format_size(res["total_storage_bytes"].as_u64().unwrap_or(0))
                );
            }
            ExitCode::SUCCESS
        }
        Commands::Pin { snapshot_id } => {
            if update_snapshot_pinned(&p, &snapshot_id, true).is_none() {
                eprintln!("Error: Snapshot {snapshot_id} not found.");
                return ExitCode::from(1);
            }
            println!("✓ Pinned snapshot {snapshot_id} (will survive automatic cleanup).");
            ExitCode::SUCCESS
        }
        Commands::Unpin { snapshot_id } => {
            if update_snapshot_pinned(&p, &snapshot_id, false).is_none() {
                eprintln!("Error: Snapshot {snapshot_id} not found.");
                return ExitCode::from(1);
            }
            println!("✓ Unpinned snapshot {snapshot_id}.");
            ExitCode::SUCCESS
        }
        Commands::Delete { snapshot_id } => {
            if delete_snapshot(&p, &snapshot_id) {
                println!("✓ Deleted snapshot {snapshot_id}");
                ExitCode::SUCCESS
            } else {
                eprintln!("Error: Could not delete snapshot {snapshot_id}");
                ExitCode::from(1)
            }
        }
        Commands::Configs { category, json } => {
            let settings = get_settings(&p);
            let mut cfgs = discover_all_configs(
                &p.home,
                Some(&settings.enabled_categories),
                Some(&settings.extra_paths),
            );
            if let Some(ref cat) = category {
                let cl = cat.to_ascii_lowercase();
                cfgs.retain(|_, v| v.category.to_ascii_lowercase() == cl);
            }
            if json {
                if let Ok(v) = serde_json::to_value(&cfgs) {
                    print_json(&v);
                }
                return ExitCode::SUCCESS;
            }
            println!("{:<14} {:<9} PATH", "CATEGORY", "SIZE");
            println!("{}", "-".repeat(80));
            let mut rows: Vec<_> = cfgs.values().collect();
            rows.sort_by(|a, b| a.category.cmp(&b.category).then(a.rel_path.cmp(&b.rel_path)));
            for meta in &rows {
                println!("{:<14} {:<9} {}", meta.category, format_size(meta.size), meta.rel_path);
            }
            println!("\nTotal: {} tracked file(s)", rows.len());
            ExitCode::SUCCESS
        }
        Commands::Ui => {
            let code = Command::new("omarchy-shell")
                .args(["shell", "toggle", "daemon0.config-timemachine"])
                .status()
                .map(|s| s.code().unwrap_or(1))
                .unwrap_or(1);
            ExitCode::from((code & 0xff) as u8)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::{cas_get_bytes, cas_store_bytes, StoragePaths};
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn cas_snapshot_diff_restore_and_verify_roundtrip() {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let tmp_root = std::env::temp_dir().join(format!("omarchy_tm_test_{nanos}"));
        let fake_home = tmp_root.join("home");
        let hypr_dir = fake_home.join(".config/hypr");
        fs::create_dir_all(&hypr_dir).unwrap();
        let cfg_file = hypr_dir.join("test.conf");
        fs::write(&cfg_file, "line1 = true\nline2 = false\n").unwrap();

        let p = StoragePaths::for_home(fake_home.clone());
        let (h, _, _, was_new) = cas_store_bytes(&p, b"hello world").unwrap();
        assert!(was_new);
        assert_eq!(cas_get_bytes(&p, &h).unwrap(), b"hello world");

        let s1 = create_snapshot(&p, Some("Test 1"), "manual", &[], "", true).unwrap();
        assert_eq!(s1["fileCount"].as_u64(), Some(1));

        // Modify file and diff against s1
        fs::write(&cfg_file, "line1 = true\nline2 = true\n").unwrap();
        let d = diff_file(&p, ".config/hypr/test.conf", Some(&s1), None);
        assert_eq!(d["hasDiff"].as_bool(), Some(true));
        assert_eq!(d["additions"].as_u64(), Some(1));
        assert_eq!(d["deletions"].as_u64(), Some(1));

        // Verify CAS integrity & restore
        let rep = verify_integrity(&p);
        assert_eq!(rep["healthy"].as_bool(), Some(true));

        let sid = s1["id"].as_str().unwrap();
        let r = restore_snapshot(&p, sid, None, None);
        assert_eq!(r["success"].as_bool(), Some(true));
        assert_eq!(fs::read_to_string(&cfg_file).unwrap(), "line1 = true\nline2 = false\n");

        let _ = fs::remove_dir_all(&tmp_root);
    }
}

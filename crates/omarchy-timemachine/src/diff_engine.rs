use crate::discovery::discover_all_configs;
use crate::storage::{cas_get_bytes, cas_store_file, StoragePaths};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

fn get_file_content(p: &StoragePaths, snapshot: Option<&Value>, rel_path: &str) -> Option<String> {
    match snapshot {
        None => {
            let abs = p.home.join(rel_path);
            if !abs.is_file() {
                return None;
            }
            let bytes = fs::read(abs).ok()?;
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }
        Some(snap) => {
            let h = snap
                .get("files")?
                .get(rel_path)?
                .get("hash")?
                .as_str()?;
            let bytes = cas_get_bytes(p, h).ok()?;
            Some(String::from_utf8_lossy(&bytes).into_owned())
        }
    }
}

#[derive(Clone, Copy)]
enum DiffOp<'a> {
    Eq(&'a str),
    Del(&'a str),
    Add(&'a str),
}

fn compute_line_ops<'a>(a: &[&'a str], b: &[&'a str]) -> Vec<DiffOp<'a>> {
    // Strip common prefix/suffix so large files stay O(changed^2) fast
    let mut pre = 0usize;
    while pre < a.len() && pre < b.len() && a[pre] == b[pre] {
        pre += 1;
    }
    let mut suf = 0usize;
    while suf < (a.len() - pre)
        && suf < (b.len() - pre)
        && a[a.len() - 1 - suf] == b[b.len() - 1 - suf]
    {
        suf += 1;
    }

    let mut ops = Vec::with_capacity(a.len() + b.len());
    for line in &a[..pre] {
        ops.push(DiffOp::Eq(line));
    }

    let mid_a = &a[pre..a.len() - suf];
    let mid_b = &b[pre..b.len() - suf];
    let n = mid_a.len();
    let m = mid_b.len();

    if n * m > 4_000_000 {
        for l in mid_a {
            ops.push(DiffOp::Del(l));
        }
        for l in mid_b {
            ops.push(DiffOp::Add(l));
        }
    } else {
        let mut dp = vec![0u32; (n + 1) * (m + 1)];
        let w = m + 1;
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                dp[i * w + j] = if mid_a[i] == mid_b[j] {
                    dp[(i + 1) * w + (j + 1)] + 1
                } else {
                    dp[(i + 1) * w + j].max(dp[i * w + (j + 1)])
                };
            }
        }
        let (mut i, mut j) = (0usize, 0usize);
        while i < n && j < m {
            if mid_a[i] == mid_b[j] {
                ops.push(DiffOp::Eq(mid_a[i]));
                i += 1;
                j += 1;
            } else if dp[(i + 1) * w + j] >= dp[i * w + (j + 1)] {
                ops.push(DiffOp::Del(mid_a[i]));
                i += 1;
            } else {
                ops.push(DiffOp::Add(mid_b[j]));
                j += 1;
            }
        }
        while i < n {
            ops.push(DiffOp::Del(mid_a[i]));
            i += 1;
        }
        while j < m {
            ops.push(DiffOp::Add(mid_b[j]));
            j += 1;
        }
    }

    for line in &a[a.len() - suf..] {
        ops.push(DiffOp::Eq(line));
    }
    ops
}

fn parse_diff_hunks(from_text: &str, to_text: &str, from_name: &str, to_name: &str) -> Value {
    if from_text == to_text {
        return json!({
            "hasDiff": false,
            "additions": 0,
            "deletions": 0,
            "rawText": "",
            "lines": []
        });
    }

    let a_lines: Vec<&str> = from_text.lines().collect();
    let b_lines: Vec<&str> = to_text.lines().collect();
    let ops = compute_line_ops(&a_lines, &b_lines);

    // Build unified hunks with 3 lines of context
    let is_changed: Vec<bool> = ops.iter().map(|op| !matches!(op, DiffOp::Eq(_))).collect();
    if !is_changed.iter().any(|&c| c) {
        return json!({
            "hasDiff": false,
            "additions": 0,
            "deletions": 0,
            "rawText": "",
            "lines": []
        });
    }

    let mut include = vec![false; ops.len()];
    for (idx, &chg) in is_changed.iter().enumerate() {
        if chg {
            let start = idx.saturating_sub(3);
            let end = (idx + 4).min(ops.len());
            for flag in &mut include[start..end] {
                *flag = true;
            }
        }
    }

    let mut raw_lines = vec![format!("--- {from_name}"), format!("+++ {to_name}")];
    let mut structured = vec![
        json!({ "type": "file_header", "text": raw_lines[0], "oldLine": Value::Null, "newLine": Value::Null }),
        json!({ "type": "file_header", "text": raw_lines[1], "oldLine": Value::Null, "newLine": Value::Null }),
    ];
    let mut additions = 0usize;
    let mut deletions = 0usize;

    // Walk continuous included regions as hunks
    let mut pos = 0usize;
    let mut old_ln = 1i64;
    let mut new_ln = 1i64;
    while pos < ops.len() {
        if !include[pos] {
            match ops[pos] {
                DiffOp::Eq(_) => {
                    old_ln += 1;
                    new_ln += 1;
                }
                DiffOp::Del(_) => old_ln += 1,
                DiffOp::Add(_) => new_ln += 1,
            }
            pos += 1;
            continue;
        }
        let hunk_start = pos;
        let hunk_old_start = old_ln;
        let hunk_new_start = new_ln;
        let mut old_cnt = 0usize;
        let mut new_cnt = 0usize;
        let mut hunk_body = Vec::new();
        while pos < ops.len() && include[pos] {
            match ops[pos] {
                DiffOp::Eq(l) => {
                    hunk_body.push(("context", format!(" {l}"), Some(old_ln), Some(new_ln)));
                    old_ln += 1;
                    new_ln += 1;
                    old_cnt += 1;
                    new_cnt += 1;
                }
                DiffOp::Del(l) => {
                    deletions += 1;
                    hunk_body.push(("delete", format!("-{l}"), Some(old_ln), None));
                    old_ln += 1;
                    old_cnt += 1;
                }
                DiffOp::Add(l) => {
                    additions += 1;
                    hunk_body.push(("add", format!("+{l}"), None, Some(new_ln)));
                    new_ln += 1;
                    new_cnt += 1;
                }
            }
            pos += 1;
        }
        let _ = hunk_start;
        let hdr = format!("@@ -{hunk_old_start},{old_cnt} +{hunk_new_start},{new_cnt} @@");
        raw_lines.push(hdr.clone());
        structured.push(json!({
            "type": "header",
            "text": hdr,
            "oldLine": Value::Null,
            "newLine": Value::Null,
        }));
        for (ty, txt, ol, nl) in hunk_body {
            raw_lines.push(txt.clone());
            structured.push(json!({
                "type": ty,
                "text": txt,
                "oldLine": ol,
                "newLine": nl,
            }));
        }
    }

    json!({
        "hasDiff": true,
        "additions": additions,
        "deletions": deletions,
        "rawText": raw_lines.join("\n"),
        "lines": structured,
    })
}

pub fn diff_file(
    p: &StoragePaths,
    rel_path: &str,
    snapshot_a: Option<&Value>,
    snapshot_b: Option<&Value>,
) -> Value {
    let label_a = snapshot_a
        .and_then(|s| s.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("Live Disk");
    let label_b = snapshot_b
        .and_then(|s| s.get("name"))
        .and_then(|v| v.as_str())
        .unwrap_or("Live Disk");

    let ca = get_file_content(p, snapshot_a, rel_path);
    let cb = get_file_content(p, snapshot_b, rel_path);

    let (status, ta, tb) = match (ca, cb) {
        (None, Some(b)) => ("added", String::new(), b),
        (Some(a), None) => ("deleted", a, String::new()),
        (Some(a), Some(b)) => {
            let st = if a != b { "modified" } else { "unchanged" };
            (st, a, b)
        }
        (None, None) => {
            return json!({
                "file": rel_path,
                "status": "missing",
                "hasDiff": false,
                "additions": 0,
                "deletions": 0,
                "rawText": "",
                "lines": [],
            });
        }
    };

    let mut res = parse_diff_hunks(
        &ta,
        &tb,
        &format!("a/{rel_path} ({label_a})"),
        &format!("b/{rel_path} ({label_b})"),
    );
    if let Some(obj) = res.as_object_mut() {
        obj.insert("file".into(), json!(rel_path));
        obj.insert("status".into(), json!(status));
    }
    res
}

pub fn compare_snapshots(p: &StoragePaths, snapshot_a: Option<&Value>, snapshot_b: Option<&Value>) -> Value {
    let files_a: BTreeMap<String, (String, String)> = snapshot_a
        .and_then(|s| s.get("files"))
        .and_then(|v| v.as_object())
        .map(|obj| {
            obj.iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        (
                            v.get("hash").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                            v.get("category").and_then(|x| x.as_str()).unwrap_or("General").to_string(),
                        ),
                    )
                })
                .collect()
        })
        .unwrap_or_default();

    let files_b: BTreeMap<String, (String, String)> = if let Some(sb) = snapshot_b {
        sb.get("files")
            .and_then(|v| v.as_object())
            .map(|obj| {
                obj.iter()
                    .map(|(k, v)| {
                        (
                            k.clone(),
                            (
                                v.get("hash").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                                v.get("category").and_then(|x| x.as_str()).unwrap_or("General").to_string(),
                            ),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    } else {
        let live = discover_all_configs(&p.home, None, None);
        let mut m = BTreeMap::new();
        for (rel, meta) in live {
            if let Ok((h, _, _, _)) = cas_store_file(p, &PathBuf::from(&meta.abs_path)) {
                m.insert(rel, (h, meta.category));
            }
        }
        m
    };

    let all_paths: BTreeSet<&String> = files_a.keys().chain(files_b.keys()).collect();
    let mut changed = Vec::new();
    let mut modified = 0usize;
    let mut added = 0usize;
    let mut deleted = 0usize;

    for path in all_paths {
        match (files_a.get(path), files_b.get(path)) {
            (Some((_, cat)), None) => {
                deleted += 1;
                changed.push(json!({ "file": path, "status": "deleted", "category": cat }));
            }
            (None, Some((_, cat))) => {
                added += 1;
                changed.push(json!({ "file": path, "status": "added", "category": cat }));
            }
            (Some((ha, cat)), Some((hb, _))) if ha != hb => {
                modified += 1;
                changed.push(json!({ "file": path, "status": "modified", "category": cat }));
            }
            _ => {}
        }
    }

    let total = changed.len();
    json!({
        "filesChanged": changed,
        "summary": {
            "modified": modified,
            "added": added,
            "deleted": deleted,
            "total": total,
        }
    })
}

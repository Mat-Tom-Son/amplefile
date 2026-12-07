use super::*;
use std::collections::{HashMap, HashSet};

pub fn family(root: u32, tag: &str) -> HashMap<u32, String> {
    let mut parents = Vec::new();
    let mut matched = HashSet::from([root]);
    let mut result = HashMap::new();
    let key = format!("AMPLEFILE_WINDOW_TRIAL={tag}");
    for e in fs::read_dir("/proc").into_iter().flatten().flatten() {
        let Some(id) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
            continue;
        };
        let Ok(stat) = fs::read_to_string(e.path().join("stat")) else {
            continue;
        };
        let Some((_, end)) = stat.rsplit_once(')') else {
            continue;
        };
        let fields: Vec<_> = end.split_whitespace().take(3).collect();
        if fields.len() != 3 || fields[0] == "Z" {
            continue;
        }
        let ppid = fields[1].parse::<u32>().unwrap_or(0);
        let group = fields[2].parse::<u32>().unwrap_or(0);
        if group == root
            || fs::read(e.path().join("environ"))
                .is_ok_and(|v| v.split(|&b| b == 0).any(|s| s == key.as_bytes()))
        {
            matched.insert(id);
        }
        parents.push((id, ppid));
    }
    loop {
        let mut changes = false;
        for &(id, parent) in &parents {
            if matched.contains(&parent) {
                changes |= matched.insert(id);
            }
        }
        if !changes {
            break;
        }
    }
    for id in matched {
        if let Ok(comm) = fs::read_to_string(format!("/proc/{id}/comm")) {
            result.insert(id, comm.trim().to_owned());
        }
    }
    result
}
pub fn sample(root: u32, tag: &str) -> Result<Value> {
    let mut rss = 0;
    let mut pss = 0;
    let mut parts = Vec::new();
    for (id, name) in family(root, tag) {
        let path = format!("/proc/{id}/smaps_rollup");
        let contents = fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
        let val = |key: &str| -> Result<u64> {
            Ok(contents
                .lines()
                .find_map(|l| l.strip_prefix(key))
                .ok_or("Missing memory field")?
                .split_whitespace()
                .next()
                .ok_or("Missing number")?
                .parse()?)
        };
        let r = val("Rss:")?;
        let p = val("Pss:")?;
        rss += r;
        pss += p;
        parts.push(json!({"pid":id,"name":name,"rssKiB":r,"pssKiB":p}));
    }
    if parts.is_empty() {
        return Err("Process family disappeared".into());
    }
    parts.sort_by_key(|p| p["pid"].as_u64());
    Ok(json!({"rssKiB":rss,"pssKiB":pss,"processes":parts}))
}

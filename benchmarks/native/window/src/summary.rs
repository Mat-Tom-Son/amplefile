use super::*;
fn median(mut numbers: Vec<f64>) -> f64 {
    numbers.sort_by(f64::total_cmp);
    let mid = numbers.len() / 2;
    if numbers.len().is_multiple_of(2) {
        (numbers[mid - 1] + numbers[mid]) / 2.
    } else {
        numbers[mid]
    }
}
pub fn report(raw: &Value) -> Result<Value> {
    let trials = raw["trials"].as_array().ok_or("Missing trials")?;
    let mut summary = json!({});
    let mut medians = [0.; 2];
    for (i, label) in ["released", "rust"].iter().enumerate() {
        let rows: Vec<_> = trials.iter().filter(|v| v["app"] == *label).collect();
        if rows.is_empty() {
            return Err("Missing measurements".into());
        }
        let mut values: Vec<f64> = rows
            .iter()
            .map(|v| v["selectableMs"].as_f64().ok_or("Invalid time"))
            .collect::<std::result::Result<_, _>>()?;
        medians[i] = median(values.clone());
        values.sort_by(f64::total_cmp);
        let sessions: Vec<_> = rows
            .iter()
            .filter_map(|r| r["memory"].as_array())
            .filter(|m| !m.is_empty())
            .collect();
        let first = sessions.first().ok_or("Missing memory observations")?;
        let mem = |k: &str| -> Result<f64> {
            let mut medians = Vec::new();
            for session in &sessions {
                let mb: Vec<f64> = session
                    .iter()
                    .map(|m| {
                        m[k].as_f64()
                            .map(|kb| kb / 1024.)
                            .ok_or("Missing memory field")
                    })
                    .collect::<std::result::Result<_, _>>()?;
                medians.push(median(mb));
            }
            Ok(median(medians))
        };
        summary[label] = json!({"samples":rows.len(),"medianSelectableMs":medians[i],"minSelectableMs":values.first(),"maxSelectableMs":values.last(),"p95SelectableMsNearestRank":values[(values.len()*95).div_ceil(100)-1],"medianSampledPssMiB":mem("pssKiB")?,"medianSampledRssMiB":mem("rssKiB")?,"sampledProcesses":first[0]["processes"].as_array().map(Vec::len),"memorySamples":sessions.iter().map(|s| s.len()).sum::<usize>(),"memorySessions":sessions.len()});
    }
    summary["ratioOfMedianSelectTimes"] = json!(medians[0] / medians[1]);
    summary["reductionInMedianSelectTimePercent"] = json!((1. - medians[1] / medians[0]) * 100.);
    Ok(summary)
}

/// Recalculate the external, visible-filename cadence. The GPU may present
/// unchanged frames, and an observer may miss frames between two X reads.
pub fn frames(raw: &Value) -> Result<Value> {
    let mut result = vec![];
    let array = |v: &Value| -> Result<Vec<f64>> {
        v.as_array()
            .ok_or("Missing timing series")?
            .iter()
            .map(|x| x.as_f64().ok_or_else(|| "Invalid timing sample".into()))
            .collect()
    };
    for app in ["released", "rust"] {
        let mut switches = vec![];
        let mut intervals = vec![];
        let mut sessions = vec![];
        let mut count = 0;
        for trial in raw["trials"]
            .as_array()
            .ok_or("No frame trials")?
            .iter()
            .filter(|v| v["app"] == app)
        {
            if let Some(error) = trial["error"].as_str() {
                return Err(format!("Cannot qualify a failed {app} trial: {error}").into());
            }
            let times = array(&trial["scroll"]["filenameChangesMs"])?;
            let keys = array(&trial["tabs"]["switchMs"])?;
            let inputs = array(&trial["scroll"]["sentMs"])?;
            if times.len() < 2 || keys.len() != 20 || inputs.len() != 600 {
                return Err("Incomplete input or tab series".into());
            }
            let gaps = times.windows(2).map(|w| w[1] - w[0]).collect::<Vec<_>>();
            if gaps.iter().any(|x| *x <= 0.) {
                return Err("Non-monotonic filename timestamps".into());
            }
            let gpu = |stage: &str| -> u64 {
                let mut clients = std::collections::HashMap::new();
                for row in trial[stage].as_array().into_iter().flatten() {
                    let client = &row["client"];
                    let Some(id) = client["drm-client-id"].as_str() else {
                        continue;
                    };
                    let gfx = client["drm-engine-gfx"]
                        .as_str()
                        .and_then(|s| s.strip_suffix(" ns"))
                        .and_then(|s| s.parse().ok())
                        .unwrap_or(0);
                    clients
                        .entry(id)
                        .and_modify(|v: &mut u64| *v = (*v).max(gfx))
                        .or_insert(gfx);
                }
                clients.values().sum()
            };
            sessions.push(json!({"pair":trial["pair"],"loadavg":trial["loadavg"],"wheelInputs":inputs.len(),"visibleChanges":times.len(),"tabSwitches":keys.len(),"gpuGraphicsMs":gpu("gpuAfter").saturating_sub(gpu("gpuBefore")) as f64/1e6,"longestObserverPollMs":trial["scroll"]["longestPollMs"]}));
            count += times.len();
            intervals.extend(gaps);
            switches.extend(keys);
        }
        if sessions.is_empty() {
            return Err(format!("Missing {app} session").into());
        }
        let p95 = |data: &[f64]| {
            let mut sorted = data.to_vec();
            sorted.sort_by(f64::total_cmp);
            sorted[(sorted.len() * 95).div_ceil(100) - 1]
        };
        let long = intervals.iter().filter(|x| **x > 25.).count();
        result.push(json!({"app":app,"sessions":sessions,"visibleChanges":count,"visibleIntervalMs":{"median":median(intervals.clone()),"p95":p95(&intervals),"fractionOver25Ms":long as f64/intervals.len() as f64},"tabSwitchMs":{"median":median(switches.clone()),"p95":p95(&switches)}}));
    }
    Ok(
        json!({"metric":"Time between observable changes in the filename crop and shortcut-to-restored filename and Info pixels","apps":result}),
    )
}

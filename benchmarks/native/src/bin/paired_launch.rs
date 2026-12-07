//! Recompute the pilot's launch estimate by resampling complete launch pairs.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, env, fs, path::PathBuf};
fn median(v: &mut [f64]) -> f64 {
    v.sort_by(f64::total_cmp);
    (v[(v.len() - 1) / 2] + v[v.len() / 2]) / 2.
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).map(PathBuf::from).collect();
    let [raw, out] = args.as_slice() else {
        return Err("Usage: paired_launch RAW.json NEW_REPORT.json".into());
    };
    let bytes = fs::read(raw)?;
    let v: Value = serde_json::from_slice(&bytes)?;
    let mut pairs = BTreeMap::new();
    for trial in v["trials"].as_array().ok_or("Missing trials")? {
        let id = trial["pair"].as_u64().ok_or("Missing pair id")?;
        let side = match trial["app"].as_str() {
            Some("released") => 0,
            Some("rust") => 1,
            _ => return Err("Unknown app".into()),
        };
        let value = trial["selectableMs"]
            .as_f64()
            .filter(|n| n.is_finite() && *n > 0.)
            .ok_or("Missing verified selectable time")?;
        if pairs.entry(id).or_insert([None, None])[side]
            .replace(value)
            .is_some()
        {
            return Err("Duplicate pair member".into());
        }
    }
    let pairs = pairs
        .into_values()
        .map(|p| {
            Ok([
                p[0].ok_or("Incomplete pair")?,
                p[1].ok_or("Incomplete pair")?,
            ])
        })
        .collect::<Result<Vec<_>, &str>>()?;
    if pairs.len() < 10 {
        return Err("At least ten complete pairs are needed for the pilot estimate.".into());
    }
    let baseline = median(&mut pairs.iter().map(|p| p[0]).collect::<Vec<_>>());
    let native = median(&mut pairs.iter().map(|p| p[1]).collect::<Vec<_>>());
    const DRAWS: usize = 100_000;
    let mut state = 0x56ec9f01be3a73d2u64;
    let mut ratios = Vec::with_capacity(DRAWS);
    let mut a = vec![0.; pairs.len()];
    let mut b = a.clone();
    for _ in 0..DRAWS {
        for (left, right) in a.iter_mut().zip(&mut b) {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let [released, rust] = pairs[(u128::from(state) * pairs.len() as u128 >> 64) as usize];
            *left = released;
            *right = rust;
        }
        ratios.push(median(&mut b) / median(&mut a));
    }
    ratios.sort_by(f64::total_cmp);
    // Bonferroni correction over the three predeclared primary metrics.
    let tail = 0.05 / (2. * 3.);
    let lo = ratios[(DRAWS as f64 * tail).floor() as usize];
    let hi = ratios[(DRAWS as f64 * (1. - tail)).floor() as usize];
    let report = json!({"scenario":"UI-01 Linux virtual display launch pilot","evidenceSha256":format!("{:x}",Sha256::digest(bytes)),"completePairs":pairs.len(),"releasedMedianMs":baseline,"nativeMedianMs":native,"nativeOverRelease":native/baseline,"pairedBootstrapInterval":[lo,hi],"resamples":DRAWS,"familyConfidence":0.95,"plannedComparisons":3,"seed":"56ec9f01be3a73d2","estimator":"ratio of median times, percentile interval, paired resampling with replacement","pilotMeetsNumericThreshold":hi<=0.70,"physicalDisplayQualified":false});
    serde_json::to_writer_pretty(
        fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(out)?,
        &report,
    )?;
    Ok(())
}

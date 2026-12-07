use super::*;
fn median(mut numbers: Vec<f64>) -> f64 {
    numbers.sort_by(f64::total_cmp);
    let mid = numbers.len() / 2;
    if numbers.len() % 2 == 0 {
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
        let memory = rows
            .iter()
            .filter_map(|r| r["memory"].as_array())
            .find(|m| !m.is_empty())
            .ok_or("Missing memory observations")?;
        let mem = |k: &str| -> Result<f64> {
            let mb: Vec<f64> = memory
                .iter()
                .map(|m| {
                    m[k].as_f64()
                        .map(|kb| kb / 1024.)
                        .ok_or("Missing memory field")
                })
                .collect::<std::result::Result<_, _>>()?;
            Ok(median(mb))
        };
        summary[label] = json!({"samples":rows.len(),"medianSelectableMs":medians[i],"minSelectableMs":values.first(),"maxSelectableMs":values.last(),"p95SelectableMsNearestRank":values[(values.len()*95).div_ceil(100)-1],"medianSampledPssMiB":mem("pssKiB")?,"medianSampledRssMiB":mem("rssKiB")?,"sampledProcesses":memory[0]["processes"].as_array().map(Vec::len),"memorySamples":memory.len()});
    }
    summary["ratioOfMedianSelectTimes"] = json!(medians[0] / medians[1]);
    summary["reductionInMedianSelectTimePercent"] = json!((1. - medians[1] / medians[0]) * 100.);
    Ok(summary)
}

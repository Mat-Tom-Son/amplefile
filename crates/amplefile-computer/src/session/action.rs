use super::*;

pub(super) fn steps(cap: &Capture, p: &Value) -> Result<Vec<Value>> {
    let actions = p["actions"]
        .as_array()
        .filter(|a| !a.is_empty() && a.len() <= 20)
        .ok_or_else(|| bad("Supply 1 to 20 actions."))?;
    let mut previous: Option<Value> = None;
    let mut steps = Vec::new();
    for a in actions {
        let kind = field(a, "action", 32)?;
        if !matches!(
            kind,
            "press"
                | "click"
                | "setText"
                | "typeText"
                | "keypress"
                | "scroll"
                | "drag"
                | "moveMouse"
        ) {
            return Err(bad("Unsupported UI action."));
        }
        let target = if let Some(r) = a.get("ref") {
            let n = cap.node(r.as_str().ok_or_else(|| bad("Invalid element."))?)?;
            json!({"ref":n.wire})
        } else if a.get("x").is_some() || a.get("y").is_some() {
            point(cap, a)?
        } else if kind == "drag" {
            let path = a["path"]
                .as_array()
                .filter(|v| (2..=128).contains(&v.len()))
                .ok_or_else(|| bad("Supply a drag path of 2 to 128 points."))?;
            for v in path {
                point(cap, v)?;
            }
            point(cap, &path[0])?
        } else if matches!(kind, "typeText" | "keypress" | "scroll") {
            previous.clone().ok_or_else(|| {
                bad("Choose an observed element or a preceding click in this batch.")
            })?
        } else {
            return Err(bad(
                "An observed control or image-relative point is required.",
            ));
        };
        if matches!(kind, "press" | "setText") && target["ref"].is_null() {
            return Err(bad("This action requires an observed control."));
        }
        if matches!(kind, "setText" | "typeText")
            && a["text"].as_str().is_none_or(|s| s.len() > 32768)
        {
            return Err(bad("Text exceeds the action limit."));
        }
        if kind == "keypress"
            && a["keys"].as_array().is_none_or(|v| {
                !(1..=12).contains(&v.len())
                    || !v
                        .iter()
                        .all(|s| s.as_str().is_some_and(|k| !k.is_empty() && k.len() <= 32))
            })
        {
            return Err(bad("Invalid key sequence."));
        }
        if a.get("clickCount")
            .is_some_and(|v| !v.as_u64().is_some_and(|n| (1..=3).contains(&n)))
        {
            return Err(bad("Invalid click count."));
        }
        if a.get("button")
            .is_some_and(|v| !matches!(v.as_str(), Some("left" | "right" | "middle")))
        {
            return Err(bad("Unknown mouse button."));
        }
        for key in ["scrollX", "scrollY"] {
            if a.get(key).is_some_and(|v| {
                !v.as_f64()
                    .is_some_and(|n| n.is_finite() && n.abs() <= 5000.)
            }) {
                return Err(bad("Invalid scroll distance."));
            }
        }
        if kind == "click" {
            previous = Some(target.clone());
        }
        #[cfg(target_os = "linux")]
        let policy = if kind == "keypress" || (kind == "click" && target.get("x").is_some()) {
            "foreground"
        } else {
            "background"
        };
        #[cfg(target_os = "macos")]
        let policy = "default";
        steps.push(
            json!({"lookId":cap.look,"action":kind,"target":target,"params":a,"policy":policy}),
        );
    }
    Ok(steps)
}
fn point(cap: &Capture, v: &Value) -> Result<Value> {
    let (width, height) = cap.image_size.ok_or_else(|| {
        bad("Observe the window again in visual mode before using image coordinates.")
    })?;
    let coord = |key: &str, bound: u64| {
        v[key].as_f64()
            .filter(|n| n.is_finite() && *n >= 0. && *n < bound as f64)
            .ok_or_else(|| bad("The coordinates are outside the observed image. Observe the window again and use points from that image."))
    };
    Ok(json!({"x":coord("x",width)?,"y":coord("y",height)?}))
}
pub(super) fn condition(cap: &Capture, p: &Value) -> Result<Value> {
    let timeout = p["timeoutMs"].as_u64().unwrap_or(10_000);
    if !(100..=60_000).contains(&timeout) {
        return Err(bad("Timeout must be between 100 and 60000 ms."));
    }
    let mut c = json!({"lookId":cap.look,"rootRef":cap.root.wire,"timeoutMs":timeout});
    if p.get("ref").is_some() && p.get("scopeRef").is_some() {
        return Err(bad("Supply either ref or scopeRef."));
    }
    if let Some(r) = p.get("ref").or_else(|| p.get("scopeRef")) {
        let n = cap.node(r.as_str().ok_or_else(|| bad("Invalid condition ref."))?)?;
        c["scopeExact"] = p.get("ref").is_some().into();
        c["scopeRef"] = n.wire.clone().into();
        if p.get("ref").is_some() {
            c["role"] = n.role.clone().into();
        }
    }
    for (k, m) in [("role", 128), ("text", 512), ("value", 4096)] {
        if let Some(v) = p.get(k) {
            if v.as_str().is_none_or(|s| s.len() > m) {
                return Err(bad("Invalid condition."));
            }
            c[k] = v.clone();
        }
    }
    if ["text", "role", "value"].iter().all(|k| c.get(k).is_none()) {
        return Err(bad("Supply a scoped UI condition."));
    }
    if c.get("value").is_some() && p.get("ref").is_none() {
        return Err(bad("A value UI condition requires an exact ref."));
    }
    if c.get("role").is_some()
        && c.get("text").is_none()
        && c.get("value").is_none()
        && c.get("scopeRef").is_none()
    {
        return Err(bad("A role-only UI condition requires ref or scopeRef."));
    }
    let until = p["until"].as_str().unwrap_or("present");
    if !matches!(until, "present" | "absent") {
        return Err(bad("Invalid wait condition."));
    }
    c["gone"] = (until == "absent").into();
    Ok(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coordinates_require_the_actual_observation_and_fit_its_bounds() {
        let mut capture = Capture {
            id: "state-fixture".into(),
            look: "fixture-look".into(),
            root: Window {
                id: "@r1".into(),
                wire: "wire".into(),
                pid: 1,
                title: "Fixture".into(),
                app: "App".into(),
            },
            epoch: 0,
            time: Instant::now(),
            nodes: vec![],
            image_size: None,
        };
        let click = |x, y| json!({"actions":[{"action":"click","x":x,"y":y}]});
        assert!(steps(&capture, &click(10, 10)).is_err());
        capture.image_size = Some((320, 200));
        assert!(steps(&capture, &click(319, 199)).is_ok());
        assert!(steps(&capture, &click(320, 199)).is_err());
        assert!(steps(&capture, &click(319, 200)).is_err());
        assert!(steps(
            &capture,
            &json!({"actions":[{"action":"drag","path":[{"x":40,"y":30},{"x":400,"y":30}]}]})
        )
        .is_err());
        assert_eq!(
            condition(&capture, &json!({"value":"x"}))
                .unwrap_err()
                .to_string(),
            "A value UI condition requires an exact ref."
        );
    }
}

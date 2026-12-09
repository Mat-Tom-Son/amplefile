use super::*;

pub(super) async fn deliver(
    backend: &Native,
    mut request: Value,
    stop: &watch::Sender<bool>,
) -> std::result::Result<Value, Value> {
    let result = platform::act(backend, &request).await;
    #[cfg(target_os = "linux")]
    if request["policy"] == "background"
        && result
            .as_ref()
            .is_err_and(|error| error.code == crate::ErrorCode::ForegroundRequired)
        && !*stop.borrow()
    {
        request["policy"] = "foreground".into();
        return platform::act(backend, &request)
            .await
            .map_err(|error| platform::error_value(&error));
    }
    #[cfg(target_os = "macos")]
    let _ = (&mut request, stop);
    result.map_err(|error| platform::error_value(&error))
}

pub(super) fn stopped(steps: Vec<Value>, started_input: bool) -> Value {
    let delivery = if started_input {
        " The current action was interrupted; its external effects are uncertain."
    } else {
        ""
    };
    let text = format!(
        "Computer Control stopped.{} {} earlier action(s) returned before input stopped. Observe again before issuing more input.",
        delivery,
        steps.len(),
    );
    json!({
        "content":[{"type":"text","text":text}],
        "structuredContent":{"steps":steps,"stopped":true},
        "isError":true
    })
}

pub(super) fn uncertain(steps: Vec<Value>, total: usize, message: &str) -> Value {
    let mut interrupted_steps = steps.clone();
    interrupted_steps.push(json!({"outcome":"unknown","error":{"message":message}}));
    let mut lines = outcome_lines(
        "uncertain",
        &interrupted_steps,
        Some(steps.len()),
        total,
        None,
        None,
    );
    lines.push("Observe again before issuing more input.".into());
    json!({
        "content":[{"type":"text","text":lines.join("\n")}],
        "structuredContent":{"steps":steps,"outcome":"uncertain","interrupted":true},
        "isError":true,
    })
}

pub(super) fn outcome_lines(
    outcome: &str,
    steps: &[Value],
    stopped: Option<usize>,
    total: usize,
    verification: Option<&str>,
    condition: Option<&Value>,
) -> Vec<String> {
    let mut lines = Vec::new();
    if outcome != "worked" {
        let stopping = stopped
            .map(|at| format!(" (stopped at action {} of {total})", at + 1))
            .unwrap_or_default();
        lines.push(format!("Outcome: {outcome}{stopping}."));
    }
    if let Some(at) = stopped.filter(|at| *at > 0) {
        let earlier = steps
            .iter()
            .take(at)
            .enumerate()
            .map(|(idx, step)| {
                let status = if step["outcome"] == "worked" {
                    "worked"
                } else {
                    "outcome uncertain"
                };
                format!("{} {status}", idx + 1)
            })
            .collect::<Vec<_>>();
        lines.push(format!(
            "Earlier actions: {}. Do not repeat them automatically.",
            earlier.join(", ")
        ));
    }
    let postcondition_error = match verification {
        Some("unverified") => Some("The action was delivered, but part of the window could not be read (or it is larger than the scan limit), so its postcondition could not be established. Observe again before deciding what to do next.".into()),
        Some("failed") => condition.and_then(|value| value["timeoutMs"].as_u64())
            .map(|timeout| format!("The action was delivered but its postcondition was not satisfied within {timeout}ms.")),
        _ => None,
    };
    if let Some(error) = postcondition_error.or_else(|| {
        steps
            .iter()
            .find_map(|step| step["error"]["message"].as_str().map(str::to_owned))
    }) {
        lines.push(error);
    }
    if let Some(status) = verification {
        lines.push(format!("Postcondition: {status}."));
    }
    lines
}

pub(super) async fn bounded_delivery<T>(
    delivery: impl std::future::Future<Output = T>,
    timeout: Duration,
) -> std::result::Result<T, tokio::time::error::Elapsed> {
    tokio::time::timeout(timeout, delivery).await
}

pub(super) fn already_satisfied(capture: &Capture, condition: &Value) -> bool {
    let nodes = match condition["scopeRef"].as_str() {
        Some(reference) => {
            let Some((index, node)) = capture
                .nodes
                .iter()
                .enumerate()
                .find(|(_, n)| n.wire == reference)
            else {
                return false;
            };
            let end = if condition["scopeExact"] == true {
                index + 1
            } else {
                node.end
            };
            &capture.nodes[index..end]
        }
        None => &capture.nodes,
    };
    let text = condition["text"].as_str().map(str::to_lowercase);
    let found = nodes.iter().any(|node| {
        text.as_ref().is_none_or(|expected| {
            format!("{} {} {}", node.name, node.text, node.value)
                .to_lowercase()
                .contains(expected)
        }) && condition["role"]
            .as_str()
            .is_none_or(|role| node.role.eq_ignore_ascii_case(role))
            && condition["value"].as_str().is_none_or(|value| {
                node.value_readable && node.value.trim().eq_ignore_ascii_case(value)
            })
    });
    if condition["gone"] == true {
        !found && !nodes.iter().any(|node| node.truncated)
    } else {
        found
    }
}

pub(super) fn text_outcome(
    current: &'static str,
    actions: &[Value],
    before: &Capture,
    after: &Capture,
) -> &'static str {
    if actions.is_empty() || actions.iter().any(|action| action["action"] != "setText") {
        return current;
    }
    let mut writes = std::collections::BTreeMap::<&str, Vec<&str>>::new();
    for action in actions {
        if let (Some(target), Some(text)) = (action["ref"].as_str(), action["text"].as_str()) {
            writes.entry(target).or_default().push(text);
        }
    }
    fn readable<'a>(capture: &'a Capture, reference: &str) -> Option<&'a str> {
        let node = capture.node(reference).ok()?;
        let role = format!("{} {}", node.role, node.subrole).to_ascii_lowercase();
        (node.value_readable && !role.contains("password") && !role.contains("secure"))
            .then_some(node.value.as_str())
    }
    let mut matched = !writes.is_empty();
    for (target, texts) in writes {
        let Some((&expected, earlier)) = texts.split_last() else {
            continue;
        };
        // A shared prefix of two bounded outline values cannot prove a revert.
        if expected.chars().count() >= 512 {
            matched = false;
            continue;
        }
        let actual = readable(after, target);
        if actual != Some(expected) {
            matched = false;
            if actual.is_some_and(|actual| {
                readable(before, target) == Some(actual) || earlier.contains(&actual)
            }) {
                return "did not work";
            }
        }
    }
    if matched {
        "worked"
    } else {
        current
    }
}

pub(super) async fn without_successor(
    backend: Option<&Native>,
    root: &Window,
    steps: Vec<Value>,
    total: usize,
    condition: Option<&Value>,
    error: io::Error,
    interrupted: bool,
) -> Result<Value> {
    if steps.iter().all(|step| step["outcome"] == "didnt") {
        return Err(error);
    }
    // A failed root probe or a new helper's references cannot establish
    // that the original window closed.
    let closed = if let Some(backend) = backend {
        platform::list_roots(backend, &json!({"pid":root.pid}))
            .await
            .ok()
            .is_some_and(|result| {
                result["roots"].as_array().is_some_and(|roots| {
                    !roots
                        .iter()
                        .any(|candidate| candidate["rootRef"] == root.wire)
                })
            })
    } else {
        false
    };
    let delivery = if interrupted {
        "The action may have been delivered"
    } else {
        "The action was delivered"
    };
    let source = format!("{} — {}", root.app, root.title);
    let mut text = if closed {
        format!(
            "{delivery}, and its source root {source} closed before a successor observation could be captured."
        )
    } else {
        format!("{delivery}, but its source root {source} could not be observed afterward: {error}")
    };
    let postcondition = condition
        .filter(|_| closed && !interrupted)
        .map(|condition| {
            if condition["gone"] == true {
                "verified"
            } else {
                "failed"
            }
        });
    let outcome = match postcondition {
        Some("failed") => "did not work",
        Some("verified") => "worked",
        _ if steps.iter().any(|step| step["outcome"] == "unknown") => "uncertain",
        _ if interrupted => "did not work",
        _ => "worked",
    };
    for line in outcome_lines(
        outcome,
        &steps,
        interrupted.then(|| steps.len().saturating_sub(1)),
        total,
        postcondition,
        None,
    ) {
        text.push('\n');
        text.push_str(&line);
    }
    text.push_str(
        "\nNo successor state was created. Call find_roots, then observe_ui to continue.",
    );
    Ok(json!({
        "content":[{"type":"text","text":text}],
        "structuredContent":{"steps":steps,"stopped":interrupted,"postcondition":postcondition},
        "isError":false
    }))
}

pub(super) fn steps(cap: &Capture, p: &Value) -> Result<Vec<Value>> {
    let actions = p["actions"]
        .as_array()
        .filter(|a| !a.is_empty())
        .ok_or_else(|| bad("act_ui.actions must contain at least one action."))?;
    if actions.len() > 20 {
        return Err(bad("act_ui supports at most 20 actions per transaction."));
    }
    let mut previous: Option<Value> = None;
    let mut focused = false;
    let mut steps = Vec::new();
    for a in actions {
        let mut params = a.clone();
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
        let click = matches!(kind, "click" | "press");
        let has_ref = a["ref"].as_str().is_some_and(|r| !r.trim().is_empty());
        let has_x = a["x"].as_f64().is_some();
        let has_y = a["y"].as_f64().is_some();
        if has_x != has_y {
            return Err(bad(format!("{kind} coordinates require both x and y.")));
        }
        if matches!(kind, "click" | "moveMouse") && has_ref == has_x {
            return Err(bad(format!(
                "{kind} requires exactly one target: ref or x/y coordinates."
            )));
        }
        if kind == "press" && !has_ref {
            return Err(bad("press requires an actionable ref."));
        }
        let focus_input = focused && !has_ref && matches!(kind, "typeText" | "keypress");
        let target = if focus_input {
            let (width, height) = cap
                .image_size
                .ok_or_else(|| bad("Focused keyboard input requires an image-bearing state."))?;
            json!({"x":width/2,"y":height/2})
        } else if let Some(id) = a["ref"].as_str().map(str::trim).filter(|s| !s.is_empty()) {
            let index = cap.node_index(id)?;
            let n = &cap.nodes[index];
            if click {
                focused |= n.can_focus
                    || cap.nodes[index..n.end].iter().any(|candidate| {
                        candidate.text_input || candidate.role.to_lowercase().contains("text")
                    });
            }
            if click && n.text_input {
                let center = |coordinate, size| {
                    n.rect[coordinate]
                        .as_f64()
                        .zip(n.rect[size].as_f64())
                        .filter(|(_, size)| *size > 0.0)
                        .map(|(coordinate, size)| coordinate + size / 2.0)
                };
                point(cap, &json!({"x":center("x", "w"),"y":center("y", "h")}))?
            } else {
                json!({"ref":n.wire})
            }
        } else if a.get("x").is_some() || a.get("y").is_some() {
            point(cap, a)?
        } else if kind == "drag" {
            let path = a["path"]
                .as_array()
                .filter(|v| (2..=128).contains(&v.len()))
                .ok_or_else(|| bad("Supply a drag path of 2 to 128 points."))?;
            let path = path
                .iter()
                .map(|v| {
                    if let Some(pair) = v.as_array().filter(|p| p.len() == 2) {
                        point(cap, &json!({"x":pair[0],"y":pair[1]}))
                    } else {
                        point(cap, v)
                    }
                })
                .collect::<Result<Vec<_>>>()?;
            let target = path[0].clone();
            params["path"] = json!(path);
            target
        } else if kind == "scroll" {
            previous.clone().ok_or_else(|| {
                bad("Choose an observed element or a preceding click in this batch.")
            })?
        } else {
            return Err(bad(
                "An observed control or image-relative point is required.",
            ));
        };
        if kind == "setText" && target["ref"].is_null() {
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
            return Err(bad("clickCount must be an integer from 1 to 3."));
        }
        if a.get("button")
            .is_some_and(|v| !matches!(v.as_str(), Some("left" | "right" | "middle")))
        {
            return Err(bad("Unknown mouse button."));
        }
        if kind == "scroll" {
            let delta = |key| a[key].as_f64().unwrap_or(0.0);
            let (x, y) = (delta("scrollX"), delta("scrollY"));
            if x == 0.0 && y == 0.0 {
                return Err(bad("scroll requires a non-zero scrollX or scrollY delta."));
            }
            params["scrollX"] = json!(x.round().clamp(-10_000.0, 10_000.0));
            params["scrollY"] = json!(y.round().clamp(-10_000.0, 10_000.0));
        }
        if kind == "click" {
            focused |= target.get("x").is_some();
            previous = Some(target.clone());
        }
        #[cfg(target_os = "linux")]
        let policy = if focus_input || kind == "keypress" || (click && target.get("x").is_some()) {
            "foreground"
        } else {
            "background"
        };
        #[cfg(target_os = "macos")]
        let policy = "default";
        steps.push(
            json!({"lookId":cap.look,"action":kind,"target":target,"params":params,"policy":policy}),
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
    fn timed_out_dispatch_drops_the_native_future_and_keeps_earlier_steps() {
        let rt = runtime().unwrap();
        let locked = AsyncMutex::new(());
        let first = json!({"outcome":"worked"});
        let result = rt.block_on(async {
            let timed_out = bounded_delivery(
                async {
                    let _guard = locked.lock().await;
                    std::future::pending::<()>().await;
                },
                Duration::from_millis(15),
            )
            .await;
            assert!(timed_out.is_err());
            assert!(locked.try_lock().is_ok());
            uncertain(
                vec![first.clone()],
                3,
                "Computer helper 'act' timed out; its external effects are uncertain.",
            )
        });
        assert_eq!(result["structuredContent"]["steps"], json!([first]));
        let text = result["content"][0]["text"].as_str().unwrap();
        assert_eq!(text, "Outcome: uncertain (stopped at action 2 of 3).\nEarlier actions: 1 worked. Do not repeat them automatically.\nComputer helper 'act' timed out; its external effects are uncertain.\nObserve again before issuing more input.");
    }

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
            text_search_allowed: false,
            last_element_id: 3,
            note: Default::default(),
        };
        let click = |x, y| json!({"actions":[{"action":"click","x":x,"y":y}]});
        assert!(steps(&capture, &click(10, 10)).is_err());
        capture.image_size = Some((320, 200));
        assert!(steps(&capture, &click(319, 199)).is_ok());
        assert!(steps(&capture, &click(320, 199)).is_err());
        assert!(steps(&capture, &click(319, 200)).is_err());
        for (action, message) in [
            (
                json!({"action":"click","x":10.5}),
                "click coordinates require both x and y.",
            ),
            (
                json!({"action":"click","ref":"@e1","x":1,"y":1}),
                "click requires exactly one target: ref or x/y coordinates.",
            ),
            (
                json!({"action":"press","x":1,"y":1}),
                "press requires an actionable ref.",
            ),
            (
                json!({"action":"scroll","x":1,"y":1}),
                "scroll requires a non-zero scrollX or scrollY delta.",
            ),
            (
                json!({"action":"click","x":1,"y":1,"clickCount":1.5}),
                "clickCount must be an integer from 1 to 3.",
            ),
        ] {
            assert_eq!(
                steps(&capture, &json!({"actions":[action]}))
                    .unwrap_err()
                    .to_string(),
                message
            );
        }
        let path = steps(
            &capture,
            &json!({"actions":[{"action":"drag","path":[[0, 5], {"x":20, "y":100}]}]}),
        )
        .unwrap();
        assert_eq!(
            path[0]["params"]["path"],
            json!([{"x":0.0,"y":5.0},{"x":20.0,"y":100.0}])
        );
        let scroll = steps(
            &capture,
            &json!({"actions":[{"action":"scroll","x":1,"y":1,"scrollY":10001}]}),
        )
        .unwrap();
        assert_eq!(scroll[0]["params"]["scrollY"], 10000.0);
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

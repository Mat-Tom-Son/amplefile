use super::*;

#[derive(Clone)]
pub(super) struct Window {
    pub id: String,
    pub wire: String,
    pub pid: u64,
    pub title: String,
    pub app: String,
}
#[derive(Clone)]
pub(super) struct Node {
    pub id: String,
    pub wire: String,
    pub role: String,
    pub name: String,
    pub value: String,
    pub text: String,
    pub rect: Value,
    pub capabilities: Vec<String>,
    depth: usize,
    parent: Option<usize>,
    end: usize,
    focused: bool,
    truncated: bool,
}
#[derive(Clone)]
pub(super) struct Capture {
    pub id: String,
    pub look: String,
    pub root: Window,
    pub epoch: u64,
    pub time: Instant,
    pub nodes: Vec<Node>,
    pub image_size: Option<(u64, u64)>,
}
fn clipped(v: &Value, max: usize) -> String {
    v.as_str().unwrap_or("").chars().take(max).collect()
}
fn normalized(t: &str) -> String {
    t.trim().to_lowercase()
}
impl Data {
    pub(super) async fn find(
        &mut self,
        backend: &Arc<Mutex<HelperState>>,
        p: &Value,
    ) -> Result<Value> {
        let app = normalized(p["app"].as_str().unwrap_or(""));
        let filter = normalized(p["text"].as_str().unwrap_or(""));
        let pid = p
            .get("pid")
            .map(|v| {
                v.as_u64()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| bad("Invalid process ID."))
            })
            .transpose()?;
        for key in ["text", "app", "bundleId", "kind"] {
            if let Some(v) = p.get(key) {
                if v.as_str().is_none_or(|s| s.len() > 256) {
                    return Err(bad("Invalid root filter."));
                }
            }
        }
        let list = platform::list_roots(backend, &json!({"pid":pid}))
            .await
            .map_err(|error| {
                #[cfg(target_os = "linux")]
                if error.code == crate::ErrorCode::CapabilityDeferred {
                    return bad("Application accessibility is unavailable. Ask the person to enable accessibility in their desktop session and check Settings → Computer Control.");
                }
                io::Error::other(error)
            })?;
        let mut matches = Vec::new();
        let mut roots = HashMap::new();
        for r in list["roots"].as_array().into_iter().flatten() {
            let title = clipped(&r["title"], 512);
            let name = clipped(&r["appName"], 256);
            let text = normalized(&format!("{name} {title}"));
            if !text.contains(&filter)
                || (!app.is_empty() && normalized(&name) != app)
                || p.get("bundleId").is_some_and(|v| v != &r["bundleId"])
                || p.get("kind").is_some_and(|v| v != &r["kind"])
            {
                continue;
            }
            let Some(wire) = r["rootRef"].as_str() else {
                continue;
            };
            let Some(pid) = r["pid"].as_u64().filter(|p| *p > 0) else {
                continue;
            };
            let id = self
                .roots
                .values()
                .find(|v| v.wire == wire)
                .map(|v| v.id.clone())
                .unwrap_or_else(|| format!("@r{}", Uuid::new_v4().simple()));
            let summary = json!({"ref":id,"kind":r["kind"],"title":title,"app":name,"pid":pid,"bounds":r["bounds"],"focused":r["isFocused"]});
            let rank = (
                r["isModal"] == true,
                r["isFocused"] == true,
                r["isMain"] == true,
                r["isMinimized"] != true,
            );
            matches.push((
                std::cmp::Reverse(rank),
                r["zOrder"].as_u64().unwrap_or(u64::MAX),
                summary,
            ));
            roots.insert(
                id.clone(),
                Window {
                    id,
                    wire: wire.into(),
                    pid,
                    title,
                    app: name,
                },
            );
        }
        matches.sort_by_key(|v| (v.0, v.1));
        let count = matches.len();
        let matches = matches
            .into_iter()
            .take(20)
            .map(|v| v.2)
            .collect::<Vec<_>>();
        self.roots = matches
            .iter()
            .filter_map(|r| {
                let id = r["ref"].as_str()?;
                Some((id.to_owned(), roots.remove(id)?))
            })
            .collect();
        Ok(output(json!({"roots":matches,"totalMatches":count}), None))
    }
    pub(super) async fn observe(
        &mut self,
        backend: &Arc<Mutex<HelperState>>,
        root: &Window,
        mode: &str,
        epoch: u64,
    ) -> Result<Value> {
        if !matches!(mode, "semantic" | "visual" | "fused") {
            return Err(bad("Unsupported observation mode."));
        }
        // Native Wayland screenshots require a granted portal session even if XWayland is present.
        let visual = mode == "visual" && platform::visual_supported();
        #[cfg(target_os = "linux")]
        let wayland = crate::x11::SessionKind::detect() == crate::x11::SessionKind::Wayland;
        #[cfg(not(target_os = "linux"))]
        let wayland = false;
        if mode == "visual" && !visual && !wayland {
            return Err(bad("This window does not currently allow a native image."));
        }
        let capture = |visual: bool| json!({"rootRef":root.wire,"includeImage":visual,"maxDepth":20,"maxNodes":512,"maxDimension":if mode=="visual"{1600}else{900}});
        let mut result = platform::look(backend, &capture(visual))
            .await
            .map_err(io::Error::other)?;
        let mut nodes = Vec::new();
        flatten(&result["outline"], None, 0, &mut nodes);
        if mode == "fused"
            && nodes
                .iter()
                .all(|n| n.capabilities.is_empty() && n.value.is_empty())
            && platform::visual_supported()
        {
            result = platform::look(backend, &capture(true))
                .await
                .map_err(io::Error::other)?;
            nodes.clear();
            flatten(&result["outline"], None, 0, &mut nodes);
        }
        let look = field(&result, "lookId", 256)?.to_owned();
        let id = format!("state-{}", Uuid::new_v4().simple());
        let (outline, rendered, truncated) = folded_outline(&nodes);
        let dimensions = result["image"]["width"]
            .as_u64()
            .zip(result["image"]["height"].as_u64());
        let image = result
            .get_mut("image")
            .and_then(|v| v.get_mut("jpegBase64"))
            .map(Value::take)
            .filter(|v| v.as_str().is_some_and(|s| s.len() <= 8 * 1024 * 1024))
            .map(|data| json!({"type":"image","mimeType":"image/png","data":data}));
        if mode == "visual" && image.is_none() && !wayland {
            return Err(bad("This window could not provide a bounded screenshot."));
        }
        let detail = json!({"stateId":id,"root":root.id,"title":root.title,"complete":result["complete"],
            "nodeCount":nodes.len(),"outline":outline});
        let render_limit = if truncated {
            ", folded output truncated"
        } else {
            ""
        };
        let text = format!("Observed {mode} {} {} — {}\n\nOutline ({} nodes, stateId {id}{render_limit}):\n{rendered}",
            root.id, root.app, root.title, nodes.len());
        let mut content = vec![json!({"type":"text","text":text})];
        let image_size = image.as_ref().and(dimensions);
        content.extend(image);
        let answer = json!({"content":content,"structuredContent":detail,"isError":false});
        self.captures
            .retain(|c| c.time.elapsed() < Duration::from_secs(1800) && c.root.id != root.id);
        if self.captures.len() >= 8 {
            self.captures.remove(0);
        }
        self.captures.push(Capture {
            id,
            look,
            root: root.clone(),
            epoch,
            time: Instant::now(),
            nodes,
            image_size,
        });
        Ok(answer)
    }
}
fn flatten(v: &Value, parent: Option<usize>, depth: usize, into: &mut Vec<Node>) {
    if depth > 24 || into.len() >= 512 {
        return;
    }
    let Some(wire) = v["ref"].as_str() else {
        return;
    };
    let index = into.len();
    let caps = [
        ("press", "canPress"),
        ("setText", "canSetValue"),
        ("readText", "valueReadable"),
        ("scroll", "canScroll"),
    ]
    .iter()
    .filter(|(_, flag)| v[*flag] == true)
    .map(|(k, _)| (*k).into())
    .collect();
    into.push(Node {
        id: format!("@e{}", index + 1),
        wire: wire.to_owned(),
        role: clipped(&v["role"], 128),
        name: clipped(&v["title"], 512),
        value: clipped(&v["value"], 512),
        text: clipped(&v["description"], 256),
        rect: v["rect"].clone(),
        capabilities: caps,
        depth,
        parent,
        end: index + 1,
        focused: v["focused"] == true,
        truncated: v["truncated"] == true,
    });
    for child in v["children"].as_array().into_iter().flatten() {
        flatten(child, Some(index), depth + 1, into);
    }
    into[index].end = into.len();
}

fn folded_outline(nodes: &[Node]) -> (Vec<Value>, String, bool) {
    use std::fmt::Write as _;
    const MAX_LINES: usize = 150;
    const DEPTH: usize = 2;
    let mut unfolded = vec![false; nodes.len()];
    for (index, node) in nodes.iter().enumerate() {
        if node.focused
            || node.truncated
            || matches!(
                node.role.as_str(),
                "dialog" | "sheet" | "AXDialog" | "AXSheet"
            )
        {
            let mut current = Some(index);
            while let Some(index) = current {
                unfolded[index] = true;
                current = nodes[index].parent;
            }
        }
    }
    let mut index = 0;
    let mut text = String::new();
    let mut shown = Vec::new();
    while index < nodes.len() && shown.len() < MAX_LINES {
        let node = &nodes[index];
        let fold = node.end > index + 1 && node.depth >= DEPTH && !unfolded[index];
        let _ = write!(text, "{}{} {}", "  ".repeat(node.depth), node.id, node.role);
        if !node.name.is_empty() {
            let _ = write!(text, " \"{}\"", node.name.replace(['\n', '\r'], " "));
        }
        if !node.capabilities.is_empty() {
            let _ = write!(text, " {{{}}}", node.capabilities.join(","));
        }
        if node.truncated {
            text.push_str(" [truncated]");
        }
        let mut row = node.summary(false);
        row["depth"] = json!(node.depth);
        if fold {
            let mut roles = HashMap::<&str, usize>::new();
            for child in &nodes[index + 1..node.end] {
                *roles.entry(&child.role).or_default() += 1;
            }
            let mut roles: Vec<_> = roles.into_iter().collect();
            roles.sort_unstable_by_key(|(role, count)| (std::cmp::Reverse(*count), *role));
            let roles = roles
                .into_iter()
                .take(4)
                .map(|(role, count)| format!("{count} {role}{}", if count == 1 { "" } else { "s" }))
                .collect::<Vec<_>>()
                .join(", ");
            let count = node.end - index - 1;
            let _ = write!(text, " ▸ ({count}: {roles})");
            row["foldedChildren"] = json!(count);
        }
        text.push('\n');
        shown.push(row);
        index = if fold { node.end } else { index + 1 };
    }
    let truncated = index < nodes.len();
    if truncated {
        let _ = write!(
            text,
            "… render budget reached: {} more nodes not shown; use search_ui or expand_ui(@eN)",
            nodes.len() - shown.len()
        );
    }
    (shown, text.trim_end().to_owned(), truncated)
}
impl Node {
    fn summary(&self, detail: bool) -> Value {
        let mut v = json!({"ref":self.id,"role":self.role,"name":self.name,"capabilities":self.capabilities});
        if detail {
            v["value"] = self.value.clone().into();
            v["description"] = self.text.clone().into();
            v["rect"] = self.rect.clone();
        }
        v
    }
}
impl Capture {
    pub(super) fn node(&self, id: &str) -> Result<&Node> {
        self.nodes
            .iter()
            .find(|n| n.id == id)
            .ok_or_else(|| bad("This element belongs to another observation."))
    }
    pub(super) fn inspect(&self, name: &str, p: &Value) -> Result<Value> {
        let info = match name {
            "inspect_ui" => self.node(field(p, "ref", 128)?)?.summary(true),
            "expand_ui" => {
                let node = self.node(field(p, "ref", 128)?)?;
                let next = self.nodes.iter().position(|n| n.id == node.id).unwrap();
                let depth = p["depth"].as_u64().unwrap_or(3).clamp(1, 8) as usize;
                let subtree = self.nodes[next..]
                    .iter()
                    .enumerate()
                    .take_while(|(i, n)| *i == 0 || n.depth > node.depth)
                    .filter(|(_, n)| n.depth <= node.depth + depth)
                    .take(48)
                    .map(|(_, n)| n.summary(false))
                    .collect::<Vec<_>>();
                json!({"subtree":subtree})
            }
            "search_ui" => {
                let query = normalized(p["text"].as_str().unwrap_or(""));
                let role = normalized(p["role"].as_str().unwrap_or(""));
                let cap = normalized(p["capability"].as_str().unwrap_or(""));
                if query.is_empty() && role.is_empty() && cap.is_empty() {
                    return Err(bad("Supply text, role, or capability."));
                }
                let mut found = self
                    .nodes
                    .iter()
                    .filter_map(|n| {
                        if !role.is_empty() && normalized(&n.role) != role
                            || !cap.is_empty()
                                && !n.capabilities.iter().any(|c| normalized(c) == cap)
                        {
                            return None;
                        }
                        let name = normalized(&n.name);
                        let exact = name == query;
                        let prefix = name.starts_with(&query);
                        if !name.contains(&query)
                            && !normalized(&format!("{} {} {}", n.value, n.role, n.text))
                                .contains(&query)
                        {
                            return None;
                        }
                        Some((
                            std::cmp::Reverse((exact, prefix, !n.capabilities.is_empty())),
                            n,
                        ))
                    })
                    .collect::<Vec<_>>();
                found.sort_by_key(|v| v.0);
                let count = found.len();
                json!({"totalMatches":count,"matches":found.into_iter().take(12).map(|(_,n)|n.summary(false)).collect::<Vec<_>>()})
            }
            _ => unreachable!(),
        };
        Ok(output(json!({"stateId":self.id,"result":info}), None))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folded_outline_keeps_structural_paths_beyond_the_first_forty_elements() {
        let element = |id| json!({"ref":id,"role":"button","title":"Save","canPress":true});
        let widgets = (0..160)
            .map(|n| element(format!("button-{n}")))
            .collect::<Vec<_>>();
        let root = json!({
            "ref":"window","role":"window","children":[
                {"ref":"main","role":"panel","children":[
                    {"ref":"dense","role":"group","title":"Tools","children":widgets},
                    {"ref":"focused","role":"group","children":[{"ref":"entry","role":"entry","focused":true}]}
                ]},
                {"ref":"dialog","role":"dialog","title":"Status"}
            ]
        });
        let mut nodes = Vec::new();
        flatten(&root, None, 0, &mut nodes);
        let (rows, text, truncated) = folded_outline(&nodes);
        assert_eq!(nodes.len(), 166);
        assert!(!truncated);
        assert!(
            text.contains("    @e3 group \"Tools\" ▸ (160: 160 buttons)"),
            "{text}"
        );
        assert!(text.contains("      @e165 entry"), "{text}");
        assert!(text.contains("  @e166 dialog \"Status\""), "{text}");
        assert_eq!(rows[2]["foldedChildren"], 160);

        let broad = json!({"ref":"window","role":"window","children":(0..160).map(|n| element(format!("button-{n}"))).collect::<Vec<_>>()});
        nodes.clear();
        flatten(&broad, None, 0, &mut nodes);
        let (rows, text, truncated) = folded_outline(&nodes);
        assert!(truncated);
        assert_eq!(rows.len(), 150);
        assert!(text.contains("11 more nodes not shown"));
    }
}

use super::*;

#[derive(Clone)]
pub(super) struct Window {
    pub id: String,
    pub wire: String,
    pub pid: u64,
    pub title: String,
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
}
#[derive(Clone)]
pub(super) struct Capture {
    pub id: String,
    pub look: String,
    pub root: Window,
    pub epoch: u64,
    pub time: Instant,
    pub nodes: Vec<Node>,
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
            .map_err(io::Error::other)?;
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
        if mode == "visual" && !visual {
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
        let outline: Vec<_> = nodes.iter().take(40).map(|n| n.summary(false)).collect();
        let image = result
            .get_mut("image")
            .and_then(|v| v.get_mut("jpegBase64"))
            .map(Value::take)
            .filter(|v| v.as_str().is_some_and(|s| s.len() <= 8 * 1024 * 1024))
            .map(|data| json!({"type":"image","mimeType":"image/png","data":data}));
        if mode == "visual" && image.is_none() {
            return Err(bad("This window could not provide a bounded screenshot."));
        }
        let answer = output(
            json!({"stateId":id,"root":root.id,"title":root.title,"complete":result["complete"],"nodeCount":nodes.len(),"outline":outline}),
            image,
        );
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
        });
        Ok(answer)
    }
}
fn flatten(v: &Value, _parent: Option<usize>, depth: usize, into: &mut Vec<Node>) {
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
    });
    for child in v["children"].as_array().into_iter().flatten() {
        flatten(child, Some(index), depth + 1, into);
    }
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

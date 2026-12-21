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
    pub(super) subrole: String,
    pub(super) identifier: String,
    pub name: String,
    pub value: String,
    pub text: String,
    pub rect: Value,
    pub capabilities: Vec<String>,
    actions: Vec<String>,
    offscreen: bool,
    pub(super) picture_only: bool,
    pub(super) value_readable: bool,
    #[cfg(target_os = "macos")]
    show_panel_value: bool,
    pub(super) depth: usize,
    pub(super) parent: Option<usize>,
    pub(super) end: usize,
    pub(super) focused: bool,
    pub(super) selected: bool,
    pub(super) disabled: bool,
    pub(super) truncated: bool,
    pub(super) scroll_extent: Option<(u64, u64)>,
    pub(super) text_input: bool,
    pub(super) can_focus: bool,
    actionable: bool,
}
#[derive(Clone)]
pub(super) struct Capture {
    pub id: String,
    pub look: String,
    pub root: Window,
    pub epoch: u64,
    pub time: Instant,
    pub nodes: Vec<Node>,
    #[cfg(target_os = "macos")]
    pub mode: ObservationMode,
    pub image_size: Option<(u64, u64)>,
    pub text_search_allowed: bool,
    pub(super) last_element_id: usize,
    pub(super) note: note::WindowNote,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ObservationMode {
    Semantic,
    Fused,
    Visual,
    SearchText,
}

impl ObservationMode {
    pub(super) fn parse(mode: &str) -> Result<Self> {
        match mode {
            "semantic" => Ok(Self::Semantic),
            "fused" => Ok(Self::Fused),
            "visual" => Ok(Self::Visual),
            #[cfg(target_os = "macos")]
            "visualText" => Ok(Self::SearchText),
            _ => Err(bad("Unsupported observation mode.")),
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Semantic => "semantic",
            Self::Fused => "fused",
            Self::SearchText if cfg!(target_os = "macos") => "visualText",
            Self::Visual | Self::SearchText => "visual",
        }
    }

    fn read_text(self) -> &'static str {
        match self {
            Self::Semantic => "never",
            Self::Fused => "auto",
            Self::Visual | Self::SearchText => "always",
        }
    }
}
fn clipped(v: &Value, max: usize) -> String {
    v.as_str().unwrap_or("").chars().take(max).collect()
}
fn normalized(t: &str) -> String {
    t.trim().to_lowercase()
}
impl Data {
    pub(super) fn remember_root(&mut self, row: &Value) -> Option<Window> {
        let wire = row["rootRef"].as_str().filter(|s| !s.is_empty())?;
        let pid = row["pid"].as_u64().filter(|pid| *pid > 0)?;
        let id = self
            .roots
            .values()
            .find(|root| root.wire == wire && root.pid == pid)
            .map(|root| root.id.clone())
            .unwrap_or_else(|| {
                self.next_root += 1;
                format!("@r{}", self.next_root)
            });
        let window = Window {
            id: id.clone(),
            wire: wire.into(),
            pid,
            title: clipped(&row["title"], 512),
            app: clipped(&row["appName"], 256),
        };
        self.roots.insert(id, window.clone());
        Some(window)
    }

    pub(super) async fn find(&mut self, backend: &Native, p: &Value) -> Result<Value> {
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
            .map_err(native_error)?;
        let mut matches = Vec::new();
        for row in list["roots"].as_array().into_iter().flatten() {
            let title = clipped(&row["title"], 512);
            let name = clipped(&row["appName"], 256);
            if (!app.is_empty() && normalized(&name) != app)
                || p.get("bundleId").is_some_and(|v| {
                    normalized(v.as_str().unwrap_or(""))
                        != normalized(row["bundleId"].as_str().unwrap_or(""))
                })
                || p.get("kind").is_some_and(|v| v != &row["kind"])
            {
                continue;
            }
            let text_rank = if filter.is_empty() {
                1000
            } else if let Some(rank) = ranking::ranked_match(&[&name, &title], &filter) {
                rank.score
            } else {
                continue;
            };
            let score = u16::from(row["isModal"] == true) * 180
                + u16::from(row["isFocused"] == true) * 100
                + u16::from(row["isMain"] == true) * 80
                + u16::from(row["isMinimized"] != true) * 40
                + u16::from(row["isOnscreen"] == true) * 20
                + u16::from(row["windowId"].as_u64().is_some_and(|id| id > 0)) * 10
                + u16::from(!title.trim().is_empty()) * 2;
            matches.push((
                std::cmp::Reverse(text_rank),
                std::cmp::Reverse(row["isFocused"] == true),
                row["zOrder"].as_u64().unwrap_or(u64::MAX),
                std::cmp::Reverse(score),
                name,
                title,
                row,
            ));
        }
        matches.sort_by(|a, b| {
            (&a.0, &a.1, &a.2, &a.3, &a.4, &a.5).cmp(&(&b.0, &b.1, &b.2, &b.3, &b.4, &b.5))
        });
        let count = matches.len();
        let mut results = Vec::new();
        for (_, _, _, _, name, title, row) in matches.into_iter().take(12) {
            let Some(Window { id, pid, wire, .. }) = self.remember_root(row) else {
                continue;
            };
            results.push(json!({
                "ref":id,"kind":row["kind"],"title":title,"app":name,"pid":pid,"bounds":row["bounds"],
                "focused":row["isFocused"],"modal":row["isModal"],"main":row["isMain"],
                "minimized":row["isMinimized"],"onscreen":row["isOnscreen"],
                "windowId":row["windowId"],"nativeRootRef":wire,"zOrder":row["zOrder"],
                "sheetCount":row["metadata"]["sheetCount"], "pairing":row["metadata"]["pairing"],
            }));
        }
        Ok(output(json!({"roots":results,"totalMatches":count}), None))
    }

    pub(super) async fn observe(
        &mut self,
        backend: &Native,
        root: &Window,
        mode: ObservationMode,
        epoch: u64,
    ) -> Result<Value> {
        // Native Wayland screenshots require a granted portal session even if XWayland is present.
        let include_image = mode != ObservationMode::Semantic
            && platform::visual_supported()
            && !(cfg!(target_os = "macos") && mode == ObservationMode::Fused);
        #[allow(unused_mut)]
        let mut capture = json!({
            "rootRef":root.wire,
            "includeImage":include_image,
            "readText":mode.read_text(),
            "maxDepth":20,
            "maxNodes":512,
            "maxDimension":if mode==ObservationMode::Visual{1600}else{900}
        });
        #[cfg(target_os = "macos")]
        if include_image {
            capture["recognizeText"] = json!(mode == ObservationMode::SearchText);
        }
        let mut result = platform::look(backend, &capture)
            .await
            .map_err(native_error)?;
        let mut nodes = Vec::new();
        flatten(&result["outline"], None, 0, &mut nodes);
        let previous = self.captures.iter().rev().find(|c| c.root.id == root.id);
        if let Some(previous) = previous {
            super::observations::stabilize(&previous.nodes, &mut nodes);
        }
        let reason = image_reason(mode.label(), &nodes);
        let look = field(&result, "lookId", 256)?.to_owned();
        let id = format!("state-{}", Uuid::new_v4().simple());
        let (outline, rendered, truncated) = folded_outline(&nodes);
        let dimensions = result["image"]["width"]
            .as_u64()
            .zip(result["image"]["height"].as_u64());
        let key = if cfg!(target_os = "macos") {
            "pngBase64"
        } else {
            "jpegBase64"
        };
        let image = reason
            .and_then(|_| result["image"].get_mut(key))
            .map(Value::take)
            .filter(|v| {
                v.as_str().is_some_and(|s| {
                    !s.is_empty() && (cfg!(target_os = "macos") || s.len() <= 8 * 1024 * 1024)
                })
            })
            .map(|data| json!({"type":"image","mimeType":"image/png","data":data}));
        #[allow(unused_mut)]
        let mut detail = json!({"stateId":id,"root":root.id,"title":root.title,"complete":result["complete"],
            "nodeCount":nodes.len(),"outline":outline});
        let render_limit = if truncated {
            ", folded output truncated"
        } else {
            ""
        };
        let note = note::WindowNote::observe(&nodes, &result, previous.map(|cap| &cap.note));
        let note_text = note.render(root);
        #[cfg(target_os = "macos")]
        let note_text = {
            let mut note_text = note_text;
            if result["openPanel"] == true {
                note_text.push_str(
                    "\nMac Open panel. For a known path, use Command-Shift-G, observe Go to Folder, set the full path and check it before Return. Verify the selected file before pressing Open once. Check the receiving window even if the panel closes without acknowledgement.",
                );
            }
            if result["savePanel"] == true {
                note_text.push_str(
                    "\nMac Save panel. For a known destination, send Command-Shift-G and enter only the full folder path in Go to Folder. Check the path before Return. Then set just the filename in Save As, read it back and check the folder shown in Where. Press Save once. Verify the result in the receiving window. Stop at an unexpected replacement prompt.",
                );
            }
            if nodes.iter().any(|n| n.picture_only) {
                note_text.push_str(
                    "\nFor drawn controls, click the matching RecognizedText ref after checking the image. Use press only on an accessible control that offers press.",
                );
            }
            detail["mode"] = mode.label().into();
            if include_image {
                let (width, height) = dimensions
                    .filter(|_| image.is_some())
                    .ok_or_else(|| bad("The Mac helper did not return a window image."))?;
                let failed = result["image"]["ocrUnavailable"] == true;
                detail["image"] = json!({"width":width,"height":height,"origin":"topLeft","units":"pixels","ocrUnavailable":failed});
                let status = if failed {
                    " Text recognition failed. The image is still available."
                } else {
                    ""
                };
                format!("{} Window image {width} × {height} pixels, stateId {id}. Use image coordinates from the top left, x right and y down. Before the first pointer action, focus the target window and use its returned state.{status}\n{note_text}", mode.label())
            } else {
                note_text
            }
        };
        let mut text = format!(
            "Observed {} {} {} — {}. Returned the latest outline state.\n\n{note_text}\n\nOutline ({} nodes, stateId {id}{render_limit}):\n{rendered}",
            mode.label(),
            root.id,
            root.app,
            root.title,
            nodes.len()
        );
        if let Some(reason) = reason.filter(|_| image.is_some()) {
            text.push_str("\n\n");
            text.push_str(reason);
        }
        let mut content = vec![json!({"type":"text","text":text})];
        let image_size = image.as_ref().and(dimensions);
        content.extend(image);
        let answer = json!({"content":content,"structuredContent":detail,"isError":false});
        self.captures
            .retain(|c| c.time.elapsed() < Duration::from_secs(1800));
        if self.captures.len() >= 8 {
            self.captures.remove(0);
        }
        let last_element_id = nodes
            .iter()
            .filter_map(|node| node.id.strip_prefix("@e")?.parse::<usize>().ok())
            .max()
            .unwrap_or(0);
        self.captures.push(Capture {
            id,
            look,
            root: root.clone(),
            epoch,
            time: Instant::now(),
            nodes,
            #[cfg(target_os = "macos")]
            mode,
            image_size,
            text_search_allowed: cfg!(target_os = "linux")
                && include_image
                && result["readText"]["executed"] != true,
            last_element_id,
            note,
        });
        Ok(answer)
    }

    pub(super) async fn expand(
        &mut self,
        backend: &Native,
        capture: &Capture,
        args: &Value,
        epoch: u64,
    ) -> Result<Value> {
        const MAX_EXPANDED_NODES: usize = 4096;
        let reference = field(args, "ref", 128)?;
        let depth = args["depth"].as_u64().unwrap_or(3).clamp(1, 8) as usize;
        let index = capture
            .nodes
            .iter()
            .position(|node| node.id == reference)
            .ok_or_else(|| bad("This element belongs to another observation."))?;
        let target = &capture.nodes[index];
        let needs_refresh = target.truncated || capture.note.region_changed(&capture.nodes, target);
        let Some(current) = self
            .captures
            .last_mut()
            .filter(|current| needs_refresh && current.id == capture.id && current.epoch == epoch)
        else {
            return Ok(capture.render_subtree(index, depth));
        };

        let retained = capture.nodes.len() - (target.end - index);
        let budget = MAX_EXPANDED_NODES.saturating_sub(retained).min(512);
        if budget <= target.end - index && budget < 512 {
            return Ok(capture.render_subtree(index, depth));
        }
        let scoped = platform::look(
            backend,
            &json!({
                "rootRef":capture.root.wire, "baseLookId":capture.look, "scopeRef":target.wire,
                "includeImage":false, "readText":"auto", "maxDepth":20, "maxNodes":budget,
            }),
        )
        .await
        .map_err(native_error)?;
        let look = field(&scoped, "lookId", 256)?;
        let mut nodes = Vec::new();
        flatten(&scoped["outline"], None, 0, &mut nodes);
        let outside = capture.nodes[..index]
            .iter()
            .chain(&capture.nodes[target.end..])
            .map(|node| node.wire.as_str())
            .collect::<HashSet<_>>();
        if nodes.is_empty()
            || nodes
                .iter()
                .any(|node| outside.contains(node.wire.as_str()))
        {
            return Err(bad(
                "The subtree could not be observed. Observe the window again.",
            ));
        }
        // A scoped AX refresh has no new pixels. Keep the frozen image targets.
        #[cfg(target_os = "macos")]
        if index == 0 {
            nodes.extend(capture.nodes.iter().filter(|n| n.picture_only).cloned());
        }
        current.graft(index, nodes);
        current.look = look.to_owned();
        Ok(current.render_subtree(index, depth))
    }
}
fn image_reason(mode: &str, nodes: &[Node]) -> Option<&'static str> {
    match mode {
        "visual" | "visualText" => {
            Some("An image was requested explicitly for visual verification.")
        }
        "fused" if nodes.len() < 3 => {
            Some("Only a few outline nodes were found, so the look image is attached for context.")
        }
        "fused"
            if nodes
                .iter()
                .filter(|node| {
                    [&node.name, &node.text, &node.value]
                        .iter()
                        .any(|label| !label.trim().is_empty())
                })
                .count()
                * 3
                < nodes.len() =>
        {
            Some("Most outline nodes are unlabeled, so the look image is attached for context.")
        }
        _ => None,
    }
}
pub(super) fn flatten(v: &Value, parent: Option<usize>, depth: usize, into: &mut Vec<Node>) {
    // The helper appends OCR lines after the independently budgeted AX tree.
    let recognized =
        cfg!(target_os = "macos") && v["pictureOnly"] == true && v["role"] == "RecognizedText";
    if depth > 24 || (!recognized && into.len() >= 512) {
        return;
    }
    let Some(wire) = v["ref"].as_str() else {
        return;
    };
    let index = into.len();
    let mut caps: Vec<String> = [
        ("press", "canPress"),
        ("focus", "canFocus"),
        ("setValue", "canSetValue"),
        ("scroll", "canScroll"),
        ("increment", "canIncrement"),
        ("decrement", "canDecrement"),
        ("textInput", "isTextInput"),
    ]
    .iter()
    .filter(|(_, flag)| v[*flag] == true)
    .map(|(k, _)| (*k).into())
    .collect();
    let value_readable = recognized || (v["valueReadable"] != false && v.get("value").is_some());
    if recognized {
        caps.push("click".into());
    }
    if cfg!(target_os = "macos") && value_readable {
        caps.push("readText".into());
    }
    let actions = v["actions"]
        .as_array()
        .into_iter()
        .flatten()
        .take(64)
        .filter_map(Value::as_str)
        .map(|s| s.chars().take(128).collect::<String>())
        .collect::<Vec<_>>();
    let actionable = ["canPress", "canFocus", "canSetValue", "pictureOnly"]
        .iter()
        .any(|flag| v[*flag] == true)
        || !actions.is_empty();
    into.push(Node {
        id: format!("@e{}", index + 1),
        wire: wire.to_owned(),
        role: clipped(&v["role"], 128),
        subrole: clipped(&v["subrole"], 128),
        identifier: clipped(&v["identifier"], 512),
        name: clipped(&v["title"], 512),
        value: if recognized {
            v["title"].as_str().unwrap_or_default().to_owned()
        } else {
            clipped(&v["value"], 512)
        },
        text: clipped(&v["description"], 256),
        rect: v["rect"].clone(),
        capabilities: caps,
        actions,
        offscreen: v["offscreen"] == true,
        picture_only: v["pictureOnly"] == true,
        value_readable,
        #[cfg(target_os = "macos")]
        show_panel_value: v["showPanelValue"] == true,
        depth,
        parent,
        end: index + 1,
        focused: v["focused"] == true,
        selected: cfg!(target_os = "macos") && v["selected"] == true,
        disabled: cfg!(target_os = "macos") && v["disabled"] == true,
        truncated: v["truncated"] == true,
        scroll_extent: v["scrollExtent"]["seen"]
            .as_u64()
            .zip(v["scrollExtent"]["total"].as_u64()),
        text_input: v["isTextInput"] == true,
        can_focus: v["canFocus"] == true,
        actionable,
    });
    for child in v["children"].as_array().into_iter().flatten() {
        flatten(child, Some(index), depth + 1, into);
    }
    into[index].end = into.len();
}

pub(super) fn folded_outline(nodes: &[Node]) -> (Vec<Value>, String, bool) {
    use std::fmt::Write as _;
    const MAX_LINES: usize = 150;
    const DEPTH: usize = 2;
    let mut unfolded = vec![false; nodes.len()];
    for (index, node) in nodes.iter().enumerate() {
        if node.focused
            || node.selected
            || node.truncated
            || matches!(
                node.role.as_str(),
                "dialog" | "sheet" | "Dialog" | "Sheet" | "AXDialog" | "AXSheet"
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
        #[cfg(target_os = "macos")]
        if node.show_panel_value {
            let _ = write!(text, " = {}", json!(node.value));
        }
        if !node.capabilities.is_empty() {
            let _ = write!(text, " {{{}}}", node.capabilities.join(","));
        }
        for state in node.states() {
            let _ = write!(text, " [{state}]");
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
    pub(super) fn center(&self) -> Value {
        let center = |coordinate: &str, size: &str| {
            self.rect[coordinate]
                .as_f64()
                .zip(self.rect[size].as_f64())
                .filter(|(_, size)| *size > 0.0)
                .map(|(coordinate, size)| coordinate + size / 2.0)
        };
        json!({"x":center("x","w"), "y":center("y","h")})
    }

    fn states(&self) -> impl Iterator<Item = &'static str> {
        [
            (cfg!(target_os = "macos") && self.focused, "focused"),
            (self.selected, "selected"),
            (self.disabled, "disabled"),
        ]
        .into_iter()
        .filter_map(|(yes, label)| yes.then_some(label))
    }

    fn summary(&self, detail: bool) -> Value {
        let mut v = json!({"ref":self.id,"role":self.role,"name":self.name,"capabilities":self.capabilities});
        for state in self.states() {
            v[state] = true.into();
        }
        if cfg!(target_os = "macos") && self.picture_only {
            v["center"] = self.center();
        }
        #[cfg(target_os = "macos")]
        if self.show_panel_value && !detail {
            v["value"] = self.value.clone().into();
        }
        if detail {
            v["value"] = self.value.clone().into();
            v["description"] = self.text.clone().into();
            v["rect"] = self.rect.clone();
        }
        v
    }
}
impl Capture {
    pub(super) fn successor_mode(&self) -> ObservationMode {
        #[cfg(target_os = "macos")]
        if self.image_size.is_some() {
            return self.mode;
        }
        ObservationMode::Fused
    }

    pub(super) fn node_index(&self, id: &str) -> Result<usize> {
        self.nodes
            .iter()
            .position(|node| node.id == id)
            .ok_or_else(|| bad("This element belongs to another observation."))
    }

    pub(super) fn note_after_action(&mut self, response: &mut Value, reference: Option<&str>) {
        if let Some(target) = reference.and_then(|id| self.node(id).ok()) {
            let key = note::region_key(note::region_ancestor(&self.nodes, target));
            let before = self.note.render(&self.root);
            self.note.mark_action(&key);
            let after = self.note.render(&self.root);
            if let Some(text) = response["content"][0]["text"].as_str() {
                response["content"][0]["text"] = text.replacen(&before, &after, 1).into();
            }
        }
    }

    pub(super) fn search(&self, args: &Value, escalated: bool) -> Result<Value> {
        let mut response = self.inspect("search_ui", args)?;
        if let Some((summary, matches)) = response["content"][0]["text"]
            .as_str()
            .filter(|_| escalated)
            .and_then(|text| text.split_once('\n'))
        {
            response["content"][0]["text"] = format!(
                "{summary} Text recognition was run for this search after the outline had no matches.\n{matches}"
            ).into();
        }
        if let Some(text) = response["content"][0]["text"].as_str() {
            response["content"][0]["text"] =
                format!("{}\n\n{text}", self.note.render(&self.root)).into();
        }
        Ok(response)
    }

    fn graft(&mut self, index: usize, mut subtree: Vec<Node>) {
        let target = &self.nodes[index];
        let depth = target.depth;
        let end = target.end;
        let old_refs: HashMap<_, _> = self.nodes[index..end]
            .iter()
            .map(|node| (node.wire.as_str(), node.id.as_str()))
            .collect();
        for (offset, node) in subtree.iter_mut().enumerate() {
            node.id = if offset == 0 {
                target.id.clone()
            } else if let Some(id) = old_refs.get(node.wire.as_str()) {
                (*id).to_owned()
            } else {
                self.last_element_id += 1;
                format!("@e{}", self.last_element_id)
            };
            node.depth += depth;
        }
        self.nodes.splice(index..end, subtree);

        let mut ancestors: Vec<usize> = Vec::new();
        for index in 0..self.nodes.len() {
            while ancestors.len() > self.nodes[index].depth {
                if let Some(closed) = ancestors.pop() {
                    self.nodes[closed].end = index;
                }
            }
            self.nodes[index].parent = ancestors.last().copied();
            ancestors.push(index);
        }
        let end = self.nodes.len();
        for index in ancestors {
            self.nodes[index].end = end;
        }
    }

    fn render_subtree(&self, index: usize, depth: usize) -> Value {
        let target = &self.nodes[index];
        let nodes = self.nodes[index..target.end]
            .iter()
            .filter(|node| node.depth <= target.depth + depth)
            .take(150)
            .collect::<Vec<_>>();
        let path = self.path(target);
        let mut text = format!(
            "{} {} {}\npath: {path}\n",
            target.id,
            target.role,
            json!(label(target))
        );
        for node in &nodes {
            use std::fmt::Write as _;
            let _ = write!(
                text,
                "\n{}{} {} {}{}{}",
                "  ".repeat(node.depth - target.depth),
                node.id,
                node.role,
                json!(label(node)),
                if cfg!(target_os = "macos") && !node.capabilities.is_empty() {
                    format!(" {{{}}}", node.capabilities.join(","))
                } else {
                    String::new()
                },
                if node.truncated { " [truncated]" } else { "" },
            );
        }
        let subtree = nodes.iter().map(|n| n.summary(false)).collect::<Vec<_>>();
        json!({
            "content":[{"type":"text","text":text}],
            "structuredContent":{"stateId":self.id,"result":{"subtree":subtree}},
            "isError":false,
        })
    }

    pub(super) fn node(&self, id: &str) -> Result<&Node> {
        Ok(&self.nodes[self.node_index(id)?])
    }

    pub(super) fn search_has_actionable_match(&self, result: &Value) -> bool {
        result["structuredContent"]["result"]["matches"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|row| row["ref"].as_str())
            .any(|reference| self.node(reference).is_ok_and(|node| node.actionable))
    }
    pub(super) fn inspect(&self, name: &str, p: &Value) -> Result<Value> {
        let info = match name {
            "inspect_ui" => {
                let node = self.node(field(p, "ref", 128)?)?;
                let mut detail = node.summary(true);
                let mut annotations = [
                    (node.offscreen, "offscreen"),
                    (node.picture_only, "pictureOnly"),
                    (node.truncated, "truncated"),
                ]
                .into_iter()
                .filter(|(present, _)| *present)
                .map(|(_, label)| label.to_owned())
                .collect::<Vec<_>>();
                annotations.extend(node.states().map(str::to_owned));
                if let Some((seen, total)) = node.scroll_extent {
                    annotations.push(format!("scrollable {seen}/{total}"));
                }
                let path = self.path(node);
                let list = |items: &[String]| {
                    if items.is_empty() {
                        "none".to_owned()
                    } else {
                        items.join(",")
                    }
                };
                #[allow(unused_mut)]
                let mut text = format!(
                    "{} {} {}\npath: {path}\nrect: {}\nactions: {}\ncapabilities: {}\nannotations: {}",
                    node.id, node.role, json!(label(node)), node.rect,
                    list(&node.actions), list(&node.capabilities), list(&annotations),
                );
                #[cfg(target_os = "macos")]
                if node.show_panel_value {
                    text.push_str(&format!("\nvalue: {}", json!(node.value)));
                }
                detail["actions"] = json!(node.actions);
                detail["annotations"] = json!(annotations);
                detail["path"] = json!(path);
                return Ok(json!({
                    "content":[{"type":"text","text":text}],
                    "structuredContent":{"stateId":self.id,"result":detail},"isError":false,
                }));
            }
            "search_ui" => {
                let query = normalized(p["text"].as_str().unwrap_or(""));
                let role = normalized(p["role"].as_str().unwrap_or(""));
                let cap = normalized(p["capability"].as_str().unwrap_or(""));
                if query.is_empty() && role.is_empty() && cap.is_empty() {
                    return Err(bad("search_ui requires text, role, or capability. Use observe_ui for a bounded overview."));
                }
                let role_key = |s: &str| {
                    let s = normalized(s);
                    s.strip_prefix("ax")
                        .unwrap_or(&s)
                        .replace([' ', '_', '-'], "")
                };
                let role = role_key(&role);
                let mut found = self
                    .nodes
                    .iter()
                    .filter_map(|node| {
                        if !role.is_empty() && role_key(&node.role) != role
                            || !cap.is_empty()
                                && !node.capabilities.iter().any(|flag| {
                                    normalized(flag) == cap
                                        || flag == "setValue"
                                            && matches!(cap.as_str(), "settext" | "set_text")
                                        || node.value_readable && cap == "readtext"
                                })
                        {
                            return None;
                        }
                        let ranked = if query.is_empty() {
                            ranking::Match {
                                score: 1000,
                                reason: "filter",
                            }
                        } else {
                            ranking::ranked_match(
                                &[&node.name, &node.value, &node.text, &node.identifier],
                                &query,
                            )?
                        };
                        Some((ranked, node))
                    })
                    .collect::<Vec<_>>();
                found.sort_by_key(|(ranked, _)| {
                    (ranked.reason == "fuzzy", std::cmp::Reverse(ranked.score))
                });
                if found
                    .iter()
                    .take(12)
                    .all(|(ranked, _)| ranked.reason != "fuzzy")
                    && found.len() >= 12
                {
                    found.retain(|(ranked, _)| ranked.reason != "fuzzy");
                }
                let count = found.len();
                let matches = found
                    .into_iter()
                    .take(12)
                    .map(|(ranked, node)| {
                        let mut summary = node.summary(false);
                        summary["label"] = json!(label(node));
                        summary["path"] = json!(self.path(node));
                        summary["matchReason"] = json!(ranked.reason);
                        if ranked.reason == "fuzzy" {
                            summary["score"] = json!(f64::from(ranked.score) / 1000.0);
                        }
                        summary
                    })
                    .collect::<Vec<_>>();
                let mut result = json!({"totalMatches":count,"matches":matches});
                if count > 12 {
                    result["detail"] = json!(format!(
                        "Refine the query to inspect {} additional matches.",
                        count - 12
                    ));
                }
                result
            }
            _ => unreachable!(),
        };
        let structured = json!({"stateId":self.id,"result":info});
        let lines = info["matches"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|row| {
                let score = row["score"]
                    .as_f64()
                    .map_or(String::new(), |score| format!(" {score:.2}"));
                let label = row["label"]
                    .as_str()
                    .filter(|value| !value.is_empty())
                    .unwrap_or("(unlabeled)");
                let mut hints = String::new();
                if cfg!(target_os = "macos") {
                    if let Some(caps) = row["capabilities"].as_array().filter(|a| !a.is_empty()) {
                        let caps = caps
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(",");
                        hints = format!(" {{{caps}}}");
                    }
                    if let Some(value) = row.get("value") {
                        hints.push_str(&format!(" = {value}"));
                    }
                    for state in ["focused", "selected", "disabled"] {
                        if row[state] == true {
                            hints.push_str(&format!(" [{state}]"));
                        }
                    }
                    if let (Some(x), Some(y)) =
                        (row["center"]["x"].as_f64(), row["center"]["y"].as_f64())
                    {
                        hints.push_str(&format!(" center ({x},{y})"));
                    }
                }
                format!(
                    "{} {} {} [{}{score}]{hints}\n  path: {}",
                    row["ref"].as_str().unwrap_or(""),
                    row["role"]
                        .as_str()
                        .filter(|role| !role.is_empty())
                        .unwrap_or("Unknown"),
                    json!(label),
                    row["matchReason"].as_str().unwrap_or(""),
                    row["path"].as_str().unwrap_or("")
                )
            })
            .collect::<Vec<_>>();
        let total = info["totalMatches"].as_u64().unwrap_or(0);
        let plural = if total == 1 { "" } else { "es" };
        let mut text = format!(
            "Found {total} outline match{plural}; returned {}.",
            lines.len()
        );
        if let Some(detail) = info["detail"].as_str() {
            text.push(' ');
            text.push_str(detail);
        }
        text.push('\n');
        text.push_str(&lines.join("\n"));
        Ok(
            json!({"content":[{"type":"text","text":text}],"structuredContent":structured,"isError":false}),
        )
    }

    fn path(&self, node: &Node) -> String {
        let mut path = vec![node_path_segment(node)];
        let mut parent = node.parent;
        while let Some(index) = parent {
            let ancestor = &self.nodes[index];
            path.push(node_path_segment(ancestor));
            parent = ancestor.parent;
        }
        path.reverse();
        path.join(" ▸ ")
    }
}

pub(super) fn label(node: &Node) -> &str {
    [&node.name, &node.text, &node.value, &node.identifier]
        .into_iter()
        .find(|value| !value.is_empty())
        .map(String::as_str)
        .unwrap_or("")
}

fn node_path_segment(node: &Node) -> String {
    let label = label(node);
    let mut role = if node.role.is_empty() {
        "AXUnknown".to_owned()
    } else {
        node.role.clone()
    };
    if !node.subrole.is_empty() {
        role.push('/');
        role.push_str(&node.subrole);
    }
    if !label.is_empty() {
        role.push(' ');
        role.push_str(&json!(label).to_string());
    }
    role
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn save_outline_distinguishes_live_values_from_labels_and_unrelated_fields() {
        let mut nodes = Vec::new();
        flatten(
            &json!({"role":"Sheet","ref":"save","children":[
                {"role":"PopUpButton","ref":"dest","title":"Where:","value":"Nested",
                    "showPanelValue":true,"valueReadable":true},
                {"role":"TextField","ref":"name","title":"Save As:","value":"A \"fox\" 🦊.txt",
                    "showPanelValue":true,"valueReadable":true,"canSetValue":true},
                {"role":"TextField","ref":"tags","title":"Tags:","value":"not part of the name"}
            ]}),
            None,
            0,
            &mut nodes,
        );
        let (_, rendered, _) = folded_outline(&nodes);
        assert!(rendered.contains(r#"PopUpButton "Where:" = "Nested""#));
        assert!(rendered.contains(r#"TextField "Save As:" = "A \"fox\" 🦊.txt""#));
        assert!(!rendered.contains("not part of the name"));
        assert!(nodes[1].value_readable);
        assert_eq!(nodes[1].summary(false)["value"], "Nested");
        assert!(nodes[3].summary(false).get("value").is_none());
        assert_eq!(nodes[2].name, "Save As:");
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn picker_exposes_selection_and_disabled_controls_across_folds() {
        let mut nodes = Vec::new();
        flatten(
            &json!({"role":"Sheet","ref":"dialog","children":[
                {"role":"SplitGroup","ref":"group","children":[
                    {"role":"Outline","ref":"list","focused":true,"children":[
                        {"role":"Row","ref":"row","children":[
                            {"role":"TextField","ref":"item","title":"/Samples/Field Guide.txt","selected":true}
                        ]}
                    ]},
                    {"role":"Button","ref":"button","title":"Open","disabled":true}
                ]}
            ]}),
            None,
            0,
            &mut nodes,
        );
        let (rows, text, truncated) = folded_outline(&nodes);
        assert!(!truncated);
        assert!(text.contains("Outline [focused]"));
        assert!(text.contains("\"/Samples/Field Guide.txt\" [selected]"));
        assert!(text.contains("\"Open\" [disabled]"));
        assert_eq!(rows[4]["selected"], true);
        assert_eq!(rows[5]["disabled"], true);
        assert!(nodes[5].capabilities.is_empty());
    }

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

        let broad = json!({
            "ref": "window",
            "role": "window",
            "children": (0..160).map(|n| element(format!("button-{n}"))).collect::<Vec<_>>()
        });
        nodes.clear();
        flatten(&broad, None, 0, &mut nodes);
        let (rows, text, truncated) = folded_outline(&nodes);
        assert!(truncated);
        assert_eq!(rows.len(), 150);
        assert!(text.contains("11 more nodes not shown"));
    }
}

use super::*;
use std::time::Duration;

#[derive(Default)]
pub struct SelectedInfo {
    generation: u64,
    pub rows: Vec<(&'static str, String)>,
}
fn read(path: &Path) -> std::io::Result<Vec<(&'static str, String)>> {
    let md = std::fs::symlink_metadata(path)?;
    let mut rows = Vec::new();
    if let Some(parent) = path.parent() {
        rows.push(("Where", places::folder_name(parent)))
    }
    if let Ok(created) = md.created() {
        rows.push(("Created", places::date(created)))
    }
    #[cfg(target_os = "linux")]
    {
        use nix::unistd::{Gid, Group, Uid, User};
        use std::os::unix::fs::MetadataExt;
        let mode = md.mode();
        let mut glyphs = String::with_capacity(9);
        for shift in [6, 3, 0] {
            for (bit, glyph) in [(4, 'r'), (2, 'w'), (1, 'x')] {
                let set = mode & (bit << shift) != 0;
                let special = match (bit, shift) {
                    (1, 6) if mode & 0o4000 != 0 => Some(if set { 's' } else { 'S' }),
                    (1, 3) if mode & 0o2000 != 0 => Some(if set { 's' } else { 'S' }),
                    (1, 0) if mode & 0o1000 != 0 => Some(if set { 't' } else { 'T' }),
                    _ => None,
                };
                glyphs.push(special.unwrap_or(if set { glyph } else { '-' }));
            }
        }
        rows.push(("Permissions", format!("{glyphs} ({:04o})", mode & 0o7777)));
        rows.push((
            "Owner",
            User::from_uid(Uid::from_raw(md.uid()))
                .ok()
                .flatten()
                .map_or_else(|| md.uid().to_string(), |u| u.name),
        ));
        rows.push((
            "Group",
            Group::from_gid(Gid::from_raw(md.gid()))
                .ok()
                .flatten()
                .map_or_else(|| md.gid().to_string(), |g| g.name),
        ));
    }
    Ok(rows)
}
impl FileManager {
    pub fn refresh_item_info(&mut self, cx: &mut Context<Self>) {
        self.item_info.generation += 1;
        self.item_info.rows.clear();
        if self.selected.len() != 1 {
            return;
        }
        let Some(path) = self.selected.first().cloned() else {
            return;
        };
        let generation = self.item_info.generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(55))
                .await;
            if !this
                .read_with(cx, |this, _| this.item_info.generation == generation)
                .unwrap_or(false)
            {
                return;
            }
            let rows = cx
                .background_executor()
                .spawn(async move { read(&path) })
                .await;
            let _ = this.update(cx, |this, cx| {
                if this.item_info.generation == generation {
                    this.item_info.rows = rows.unwrap_or_default();
                    cx.notify()
                }
            });
        })
        .detach()
    }
}

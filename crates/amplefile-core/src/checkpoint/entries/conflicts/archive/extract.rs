use super::*;
use flate2::read::MultiGzDecoder;
use std::collections::VecDeque;
use std::io::{Seek, SeekFrom};

const MAX_CENTRAL_DIRECTORY: u64 = 256 * 1024 * 1024;
#[derive(Clone, Copy, PartialEq)]
enum Format {
    Zip,
    Tar,
    Gzip,
}
fn format(path: &Path) -> crate::CoreResult<(Format, String)> {
    let n = path
        .file_name()
        .and_then(|v| v.to_str())
        .ok_or_else(|| invalid("Choose an archive."))?;
    for (ext, f) in [
        (".tar.gz", Format::Gzip),
        (".tgz", Format::Gzip),
        (".tar", Format::Tar),
        (".zip", Format::Zip),
    ] {
        if n.to_ascii_lowercase().ends_with(ext) {
            let stem = n[..n.len() - ext.len()].trim_start_matches('.');
            return Ok((
                f,
                if stem.is_empty() || path_reserved(Path::new(stem)) {
                    format!("{} folder", n.trim_start_matches('.'))
                } else {
                    stem.into()
                },
            ));
        }
    }
    Err(invalid("Choose a ZIP, TAR, TAR.GZ, or TGZ archive.").into())
}
pub(super) fn parts(raw: &str) -> crate::CoreResult<Option<PathBuf>> {
    let name = raw.replace('\\', "/");
    let bytes = name.as_bytes();
    if raw.contains('\0')
        || name.starts_with('/')
        || bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
        || name.split('/').any(|p| p == "..")
    {
        return Err(invalid(
            "An archive entry would land outside its folder. Nothing was extracted.",
        )
        .into());
    }
    let path = name
        .split('/')
        .filter(|p| !matches!(*p, "" | "."))
        .collect::<PathBuf>();
    if path.components().count() > 128 || path.as_os_str().len() > 4096 {
        return Err(invalid("Archive entry path is too long.").into());
    }
    Ok((!path.as_os_str().is_empty()).then_some(path))
}
fn allowed(p: &Path) -> bool {
    !path_reserved(p) && !p.starts_with("__MACOSX")
}
fn target(top: &BTreeMap<String, &'static str>, fallback: &str) -> (String, &'static str, bool) {
    if top.len() == 1
        && let Some((n, k)) = top.first_key_value()
        && !n.starts_with('.')
        && !matches!(
            folded(n).as_str(),
            "agents.md" | "agents.override.md" | "claude.md"
        )
        && matches!(*k, "folder" | "file")
    {
        return (n.clone(), k, true);
    }
    (fallback.into(), "folder", false)
}
fn note_top(map: &mut BTreeMap<String, &'static str>, p: &Path, kind: &'static str) {
    let mut comps = p.components();
    let Some(top) = comps.next().and_then(|part| part.as_os_str().to_str()) else {
        return;
    };
    // Once two different top-level items are known, the name is settled.
    if map.len() >= 2 {
        return;
    }
    if comps.next().is_some() {
        map.insert(top.into(), "folder");
    } else {
        map.entry(top.into()).or_insert(kind);
    }
}
fn corrupted() -> io::Error {
    invalid("The archive is damaged or its metadata exceeds the supported limit.")
}
fn le16(b: &[u8]) -> u16 {
    u16::from_le_bytes(b[..2].try_into().expect("This slice is exactly two bytes"))
}
fn le64(b: &[u8]) -> u64 {
    u64::from_le_bytes(
        b[..8]
            .try_into()
            .expect("This slice is exactly eight bytes"),
    )
}
fn le32(b: &[u8]) -> u32 {
    u32::from_le_bytes(b[..4].try_into().expect("This slice is exactly four bytes"))
}
mod zip_directory;
use zip_directory::ReadSeek;
type OpenZip = (ZipArchive<Box<dyn ReadSeek>>, Vec<String>);
/// Bound the allocation before the ZIP library constructs its central directory.
pub(super) fn zip_directory_bounds(f: &mut File) -> crate::CoreResult<(u64, u64)> {
    let size = f.metadata()?.len();
    let end = size.min(65_557) as usize;
    let mut tail = vec![0; end];
    f.seek(SeekFrom::End(-(end as i64)))?;
    f.read_exact(&mut tail)?;
    let at = (0..end.saturating_sub(21))
        .rev()
        .find(|i| {
            tail[*i..].starts_with(b"PK\x05\x06")
                && *i + 22 + le16(&tail[*i + 20..]) as usize == end
        })
        .ok_or_else(corrupted)?;
    let rec = &tail[at..];
    let mut count = le16(&rec[10..]) as u64;
    let mut len = le32(&rec[12..]) as u64;
    if count == u16::MAX as u64 || len == u32::MAX as u64 || le32(&rec[16..]) == u32::MAX {
        let eocd = size - end as u64 + at as u64;
        let loc = eocd.checked_sub(20).ok_or_else(corrupted)?;
        f.seek(SeekFrom::Start(loc))?;
        let mut locator = [0; 20];
        f.read_exact(&mut locator)?;
        if !locator.starts_with(b"PK\x06\x07") {
            return Err(corrupted().into());
        }
        let offset = le64(&locator[8..]);
        if offset > loc.saturating_sub(56) {
            return Err(corrupted().into());
        }
        f.seek(SeekFrom::Start(offset))?;
        let mut e = [0; 56];
        f.read_exact(&mut e)?;
        if !e.starts_with(b"PK\x06\x06") {
            return Err(corrupted().into());
        };
        count = le64(&e[32..]);
        len = le64(&e[40..]);
    }
    if len > MAX_CENTRAL_DIRECTORY || len > size || count.saturating_mul(46) > len {
        return Err(corrupted().into());
    }
    Ok((len, count))
}

fn open_zip(mut f: File, op: &FileOperation) -> crate::CoreResult<OpenZip> {
    let (len, count) = zip_directory_bounds(&mut f)?;
    let size = f.metadata()?.len();
    f.rewind()?;
    let reader: Box<dyn ReadSeek> = Box::new(f.try_clone()?);
    let z = ZipArchive::new(reader)?;
    if size.saturating_sub(z.central_directory_start()) > MAX_CENTRAL_DIRECTORY + 65_700 {
        return Err(corrupted().into());
    }
    if z.has_duplicate_names() {
        let (start, base) = (z.central_directory_start(), z.offset());
        drop(z);
        return zip_directory::first_entries(f, start, base, len, count, op);
    }
    Ok((z, vec![]))
}
struct Member<'a> {
    raw: &'a str,
    kind: &'static str,
    size: u64,
    mode: u32,
    link: Option<&'a str>,
}
type Sink<'a> = dyn FnMut(Member<'_>, &mut dyn Read) -> io::Result<()> + 'a;
fn zip_members(
    file: File,
    survey: bool,
    op: &FileOperation,
    sink: &mut Sink,
) -> crate::CoreResult<()> {
    let (mut zip, repeats) = open_zip(file, op)?;
    if !survey {
        op.update(|s| {
            s.total_items = Some((zip.len() + repeats.len()) as u64);
            s.total_bytes = zip.decompressed_size().and_then(|n| n.try_into().ok());
        })?;
    }
    for raw in repeats {
        sink(
            Member {
                raw: &raw,
                kind: "repeat",
                mode: 0,
                size: 0,
                link: None,
            },
            &mut io::empty(),
        )?;
        op.item()?;
    }
    for i in 0..zip.len() {
        op.update(|_| {})?;
        let mut e = if survey {
            zip.by_index_raw(i)?
        } else {
            zip.by_index(i)?
        };
        if e.encrypted() {
            return Err(invalid("Password-protected archives cannot be extracted.").into());
        }
        let mode = e.unix_mode().unwrap_or(0o644);
        let kind = if e.is_symlink() {
            "link"
        } else if e.is_dir() {
            "folder"
        } else if matches!(mode & 0o170000, 0 | 0o100000) {
            "file"
        } else {
            "special"
        };
        let raw = e.name()?.into_owned();
        let size = e.size();
        let link = if kind == "link" && !survey && size <= 4096 {
            let mut v = vec![];
            Read::by_ref(&mut e).take(4097).read_to_end(&mut v)?;
            String::from_utf8(v).ok()
        } else {
            None
        };
        sink(
            Member {
                raw: &raw,
                kind,
                mode,
                size,
                link: link.as_deref(),
            },
            &mut e,
        )?;
        op.item()?;
    }
    Ok(())
}
fn octal(b: &[u8]) -> crate::CoreResult<u64> {
    if b[0] & 0x80 != 0 {
        let mut n = u64::from(b[0] & 0x7f);
        for byte in &b[1..] {
            n = n
                .checked_mul(256)
                .and_then(|n| n.checked_add(*byte as u64))
                .ok_or_else(corrupted)?;
        }
        return Ok(n);
    }
    let s = std::str::from_utf8(b)
        .map_err(|_| corrupted())?
        .trim_matches(['\0', ' ']);
    if s.is_empty() {
        return Ok(0);
    }
    u64::from_str_radix(s, 8)
        .map_err(|_| corrupted())
        .map_err(Into::into)
}
fn ctext(b: &[u8]) -> crate::CoreResult<&str> {
    std::str::from_utf8(&b[..b.iter().position(|&x| x == 0).unwrap_or(b.len())])
        .map_err(|_| corrupted())
        .map_err(Into::into)
}
fn pax(bytes: &[u8], fields: &mut BTreeMap<String, String>) -> crate::CoreResult<()> {
    let mut data = bytes;
    while !data.is_empty() {
        let split = data.iter().position(|&x| x == b' ').ok_or_else(corrupted)?;
        let len = std::str::from_utf8(&data[..split])
            .ok()
            .and_then(|s| s.parse::<usize>().ok())
            .filter(|n| *n > split + 2 && *n <= data.len())
            .ok_or_else(corrupted)?;
        let line = std::str::from_utf8(&data[split + 1..len])
            .map_err(|_| corrupted())?
            .trim_end_matches('\n');
        let (k, v) = line.split_once('=').ok_or_else(corrupted)?;
        if matches!(k, "path" | "size" | "linkpath") {
            fields.insert(k.into(), v.into());
        }
        data = &data[len..];
    }
    Ok(())
}
fn discard(r: &mut dyn Read, mut bytes: u64, op: &FileOperation) -> crate::CoreResult<()> {
    let mut buffer = [0; 65536];
    while bytes > 0 {
        op.update(|_| {})?;
        let n = bytes.min(buffer.len() as u64) as usize;
        r.read_exact(&mut buffer[..n])?;
        bytes -= n as u64;
    }
    Ok(())
}
fn tar_members(
    f: File,
    fmt: Format,
    survey: bool,
    op: &FileOperation,
    sink: &mut Sink,
) -> crate::CoreResult<()> {
    let mut reader: Box<dyn Read> = if fmt == Format::Gzip {
        Box::new(MultiGzDecoder::new(BufReader::new(f)))
    } else {
        Box::new(BufReader::new(f))
    };
    let mut read = 0u64;
    let mut fields = BTreeMap::new();
    let mut global = BTreeMap::new();
    loop {
        op.update(|_| {})?;
        let mut h = [0; 512];
        reader.read_exact(&mut h)?;
        read = read.saturating_add(512);
        if h.iter().all(|b| *b == 0) {
            // Consume the decoder trailer so gzip verifies its CRC before publication.
            if !survey && fmt == Format::Gzip {
                let mut pad = [0; 65536];
                let mut used = 0;
                loop {
                    op.update(|_| {})?;
                    let n = reader.read(&mut pad)?;
                    if n == 0 {
                        break;
                    }
                    used += n;
                    if used > 16 * 1024 * 1024 || pad[..n].iter().any(|b| *b != 0) {
                        return Err(corrupted().into());
                    }
                }
            }
            break;
        }
        let checksum = h
            .iter()
            .enumerate()
            .map(|(i, b)| {
                if (148..156).contains(&i) {
                    32
                } else {
                    *b as u64
                }
            })
            .sum::<u64>();
        if checksum != octal(&h[148..156])? {
            return Err(corrupted().into());
        }
        let typ = h[156];
        let header_size = octal(&h[124..136])?;
        if matches!(typ, b'L' | b'K' | b'x' | b'g') {
            if header_size > 1024 * 1024 {
                return Err(corrupted().into());
            }
            let mut b = vec![0; header_size as usize];
            reader.read_exact(&mut b)?;
            if typ == b'x' {
                pax(&b, &mut fields)?
            } else if typ == b'g' {
                pax(&b, &mut global)?
            } else {
                fields.insert(
                    if typ == b'L' { "path" } else { "linkpath" }.into(),
                    ctext(&b)?.into(),
                );
            }
            discard(&mut reader, (512 - header_size % 512) % 512, op)?;
            read = read.saturating_add(header_size.next_multiple_of(512));
            continue;
        }
        let mut attrs = global.clone();
        attrs.append(&mut fields);
        let mut raw = ctext(&h[..100])?.to_owned();
        if &h[257..263] == b"ustar\0" {
            let prefix = ctext(&h[345..500])?;
            if !prefix.is_empty() {
                raw = format!("{prefix}/{raw}")
            }
        }
        let raw = attrs.get("path").unwrap_or(&raw);
        let size = attrs
            .get("size")
            .map(|s| s.parse().map_err(|_| corrupted()))
            .transpose()?
            .unwrap_or(header_size);
        let kind = match typ {
            0 | b'0' | b'7' => "file",
            b'5' => "folder",
            b'2' => "link",
            b'1' => "hard-link",
            _ => "special",
        };
        let link = attrs
            .get("linkpath")
            .map(String::as_str)
            .unwrap_or(ctext(&h[157..257])?);
        let mode = octal(&h[100..108])? as u32;
        let mut body = (&mut reader).take(size);
        sink(
            Member {
                raw,
                kind,
                size,
                mode,
                link: Some(link),
            },
            &mut body,
        )?;
        op.item()?;
        if survey && read.saturating_add(size) >= 64 * 1024 * 1024 {
            break;
        }
        let left = body.limit();
        discard(&mut body, left, op)?;
        discard(&mut reader, (512 - size % 512) % 512, op)?;
        read = read
            .saturating_add(size)
            .saturating_add((512 - size % 512) % 512);
    }
    Ok(())
}
fn members(
    file: File,
    fmt: Format,
    survey: bool,
    op: &FileOperation,
    sink: &mut Sink,
) -> crate::CoreResult<()> {
    if fmt == Format::Zip {
        zip_members(file, survey, op, sink)
    } else {
        tar_members(file, fmt, survey, op, sink)
    }
}
fn inspect(
    state: &Path,
    p: &Path,
    op: &FileOperation,
) -> crate::CoreResult<(ArchiveReview, Witness, Destination)> {
    let r = Registry::load(state)?;
    let ep = Endpoint::new(state, &r, p, false)?;
    let w = Witness::new(&ep, p, false)?;
    if w.pin.kind() != "file" {
        return Err(invalid("Extract requires an ordinary archive file.").into());
    }
    let (fmt, fallback) = format(p)?;
    let mut top = BTreeMap::new();
    members(
        file_at(
            &ep.dir,
            path_text(Path::new(ep.name.to_str().map_err(io::Error::other)?))?,
        )?,
        fmt,
        true,
        op,
        &mut |e, _| {
            if let Some(p) = parts(e.raw)?
                && allowed(&p)
                && !matches!(e.kind, "hard-link" | "special" | "repeat")
            {
                note_top(&mut top, &p, e.kind)
            }
            Ok(())
        },
    )?;
    let (suggested, kind, _) = target(&top, &fallback);
    let n = name(&suggested)?;
    let destination = Destination::read(&ep.dir, &suggested)?;
    let existing = destination.pin;
    let mut conflicts = vec![];
    if let Some(old) = existing {
        let target_path = ep
            .path
            .parent()
            .ok_or_else(|| invalid("Invalid archive parent."))?
            .join(&suggested);
        let mut source = summary(&ep.dir, &ep.name, w.pin);
        source.kind = kind;
        source.size_bytes = None;
        conflicts.push(TransferConflict {
            key: path_text(p)?.into(),
            name: suggested.clone(),
            source,
            existing: summary(&ep.dir, &n, old),
            can_merge: kind == "folder"
                && old.kind() == "folder"
                && !package(&suggested)
                && !r.folders().iter().any(|f| f.root.starts_with(&target_path)),
            inside_clashes: None,
        });
    }
    let token = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&(
            p,
            &ep.path,
            w.pin,
            w.parent,
            &suggested,
            existing,
            &destination.tree,
            ep.scope.as_ref().map(|s| &s.id)
        ))?)
    );
    w.check(state, &r)?;
    Ok((
        ArchiveReview {
            token,
            name: suggested,
            conflicts,
        },
        w,
        destination,
    ))
}
pub fn review_extract(state: &Path, path: &Path) -> crate::CoreResult<ArchiveReview> {
    Ok(inspect(state, path, &FileOperation::default())?.0)
}
pub(in super::super) fn package(name: &str) -> bool {
    cfg!(target_os = "macos")
        && Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| {
                matches!(
                    e.to_ascii_lowercase().as_str(),
                    "app"
                        | "appex"
                        | "bundle"
                        | "plugin"
                        | "kext"
                        | "xpc"
                        | "prefpane"
                        | "saver"
                        | "qlgenerator"
                        | "mdimporter"
                        | "component"
                        | "vst"
                        | "vst3"
                        | "workflow"
                        | "action"
                        | "scptd"
                        | "pkg"
                        | "mpkg"
                        | "photoslibrary"
                        | "photolibrary"
                        | "musiclibrary"
                        | "tvlibrary"
                        | "imovielibrary"
                        | "fcpbundle"
                        | "logicx"
                        | "band"
                        | "key"
                        | "pages"
                        | "numbers"
                        | "rtfd"
                        | "xcodeproj"
                        | "xcworkspace"
                        | "playground"
                        | "xcarchive"
                        | "sparsebundle"
                )
            })
}
fn dir_at(root: &OwnedFd, relative: &Path) -> crate::CoreResult<OwnedFd> {
    let mut dir = rustix::io::dup(root)?;
    for c in relative.components() {
        let name = c.as_os_str().to_str().ok_or_else(corrupted)?;
        if let Err(err) = fs::mkdirat(&dir, name, Mode::from_raw_mode(0o755))
            && err != rustix::io::Errno::EXIST
        {
            return Err(err.into());
        }
        dir = child_dir(&dir, name)?;
    }
    Ok(dir)
}
fn relative_target(target: &str) -> bool {
    let b = target.as_bytes();
    !target.is_empty()
        && target.len() <= 4096
        && !target.contains(['\0', '\\'])
        && !target.starts_with('/')
        && !(b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':')
}
pub(super) fn safe_link(root: &Path, link: &Path) -> crate::CoreResult<bool> {
    let mut done = link
        .parent()
        .and_then(|p| p.strip_prefix(root).ok())
        .ok_or_else(corrupted)?
        .to_owned();
    let original = std::fs::read_link(link)?;
    let mut todo = VecDeque::from([original]);
    let mut traversed = 0;
    while let Some(next) = todo.pop_front() {
        let Some(s) = next.to_str() else {
            return Ok(false);
        };
        if !relative_target(s) {
            return Ok(false);
        }
        let mut pieces = s.split('/').filter(|v| !matches!(*v, "" | "."));
        while let Some(v) = pieces.next() {
            if v == ".." {
                if !done.pop() {
                    return Ok(false);
                }
                continue;
            }
            if path_reserved(Path::new(v)) {
                return Ok(false);
            }
            let file = root.join(&done).join(v);
            match std::fs::symlink_metadata(&file) {
                Ok(m) if m.is_symlink() => {
                    traversed += 1;
                    if traversed > 40 {
                        return Ok(false);
                    }
                    let remaining = pieces.collect::<PathBuf>();
                    if !remaining.as_os_str().is_empty() {
                        todo.push_front(remaining)
                    }
                    todo.push_front(std::fs::read_link(file)?);
                    break;
                }
                Ok(m) if !m.is_dir() && (pieces.clone().next().is_some() || !todo.is_empty()) => {
                    return Ok(false);
                }
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(_) => return Ok(false),
            }
            done.push(v);
        }
    }
    Ok(true)
}
pub fn prepare_extract(
    state: &Path,
    path: &Path,
    token: &str,
    mut policy: ConflictPolicy,
    op: FileOperation,
) -> crate::CoreResult<PreparedArchive> {
    op.update(|s| s.stage = "preparing".into())?;
    let (review, w, destination) = inspect(state, path, &op)?;
    if token != review.token {
        return Err(invalid("The archive or its destination changed. Review it again.").into());
    }
    let (fmt, fallback) = format(path)?;
    let base = w
        .path
        .parent()
        .ok_or_else(|| invalid("Invalid archive parent."))?
        .to_owned();
    let dir = crate::portable::root_dir_no_link(&base)?;
    reserve(
        &dir,
        if fmt == Format::Tar {
            w.pin.len as u64
        } else {
            0
        },
    )?;
    let stage = archive_stage(state, &base, &dir)?;
    let working = base.join(&stage.name);
    fs::mkdirat(&stage.dir, "content", Mode::from_raw_mode(0o700))?;
    let content = child_dir(&stage.dir, "content")?;
    let tmp = working.join("content");
    op.update(|s| {
        s.stage = "extracting".into();
        s.items_done = 0;
    })?;
    let mut skipped = Vec::new();
    let mut pending = Vec::new();
    let mut apple = Vec::new();
    let mut seen = BTreeSet::new();
    let raw = file_at(
        &dir,
        w.path
            .file_name()
            .and_then(OsStr::to_str)
            .ok_or_else(|| invalid("Invalid archive filename."))?,
    )?;
    if Pin::from(&fs::fstat(&raw)?) != w.pin {
        return Err(invalid("The archive changed.").into());
    }
    #[cfg(target_os = "macos")]
    let quarantine = raw.get_xattr("com.apple.quarantine")?;
    members(raw, fmt, false, &op, &mut |e, reader| {
        let Some(p) = parts(e.raw)? else {
            return Ok(());
        };
        op.current(e.raw)?;
        if !allowed(&p) {
            if path_reserved(&p) && e.kind != "folder" {
                skipped.push(json!({"path":p,"reason":"configuration"}));
            }
            return Ok(());
        }
        if matches!(e.kind, "hard-link" | "special" | "repeat") {
            skipped.push(json!({"path":p,"reason":e.kind}));
            return Ok(());
        }
        let parent = dir_at(&content, p.parent().ok_or_else(corrupted)?)?;
        let leaf = p
            .file_name()
            .and_then(OsStr::to_str)
            .ok_or_else(corrupted)?;
        if !seen.insert(p.clone()) {
            skipped.push(json!({"path":p,"reason":"repeat"}));
            return Ok(());
        }
        match e.kind {
            "link" => {
                if let Some(link) = e.link.filter(|link| relative_target(link)) {
                    pending.push((p, link.to_owned()));
                } else {
                    skipped.push(json!({"path":p,"reason":"link"}));
                }
            }
            "folder" => {
                dir_at(&content, &p)?;
            }
            _ => {
                let mut out = match create_output(&parent, leaf) {
                    Ok(f) => f,
                    Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {
                        skipped.push(json!({"path":p,"reason":"repeat"}));
                        return Ok(());
                    }
                    Err(err) => return Err(err.into()),
                };
                reserve(&dir, e.size)?;
                let n = stream(&mut &mut *reader, &mut out, &op, &dir, e.size)?;
                if n != e.size {
                    return Err(corrupted());
                }
                // The released extractor grants owner write and retains archived execute bits.
                out.set_permissions(std::fs::Permissions::from_mode(0o644 | (e.mode & 0o111)))?;
                if leaf.starts_with("._") {
                    apple.push(p);
                }
            }
        }
        Ok(())
    })?;
    for p in apple {
        let f = tmp.join(&p);
        let n = p
            .file_name()
            .and_then(OsStr::to_str)
            .ok_or_else(corrupted)?;
        let sibling = p.with_file_name(&n[2..]);
        let mut magic = [0; 4];
        let is_fork = File::open(&f)?.read_exact(&mut magic).is_ok() && magic == [0, 5, 22, 7];
        if seen.contains(&sibling) || is_fork {
            std::fs::remove_file(f)?;
        }
    }
    let mut links = vec![];
    for (p, t) in pending {
        op.update(|_| {})?;
        let parent = dir_at(&content, p.parent().ok_or_else(corrupted)?)?;
        match fs::symlinkat(t.as_str(), &parent, p.file_name().ok_or_else(corrupted)?) {
            Ok(()) => links.push(tmp.join(p)),
            Err(rustix::io::Errno::EXIST) => skipped.push(json!({"path":p,"reason":"repeat"})),
            Err(e) => return Err(e.into()),
        }
    }
    let mut top = BTreeMap::new();
    for entry in fs::Dir::read_from(&content)? {
        let entry = entry?;
        let key = entry.file_name();
        if !matches!(key.to_bytes(), b"." | b"..") {
            let kind = Pin::get(&content, key)?.kind();
            note_top(
                &mut top,
                Path::new(key.to_str().map_err(io::Error::other)?),
                kind,
            );
            if top.len() == 2 {
                break;
            }
        }
    }
    let (suggested, kind, single) = target(&top, &fallback);
    let safety = if single && kind == "folder" {
        tmp.join(&suggested)
    } else {
        tmp.clone()
    };
    let mut kept = vec![];
    for link in links {
        if safe_link(&safety, &link)? {
            kept.push(link)
        } else {
            std::fs::remove_file(&link)?;
            skipped.push(
                json!({"path":link.strip_prefix(&tmp).map_err(io::Error::other)?,"reason":"link"}),
            )
        }
    }
    // A shared, pinned placement plan consumes one immediate child of a fresh directory.
    fs::mkdirat(&stage.dir, "ready", Mode::from_raw_mode(0o700))?;
    let ready = child_dir(&stage.dir, "ready")?;
    let proposed = working.join("ready").join(&suggested);
    let was = if single {
        tmp.join(&suggested)
    } else {
        tmp.clone()
    };
    let input_dir = if single { &content } else { &stage.dir };
    let leaf = if single { &suggested } else { "content" };
    fs::renameat_with(input_dir, leaf, &ready, &suggested, RenameFlags::NOREPLACE)?;
    let links = kept
        .into_iter()
        .filter_map(|l| Some(proposed.join(l.strip_prefix(&was).ok()?)))
        .collect::<Vec<_>>();
    #[cfg(target_os = "macos")]
    if let Some(q) = quarantine {
        fn mark(path: &Path, q: &[u8], op: &FileOperation) -> crate::CoreResult<()> {
            op.update(|_| {})?;
            xattr::set(path, "com.apple.quarantine", q)?;
            if std::fs::symlink_metadata(path)?.is_dir() {
                for entry in std::fs::read_dir(path)? {
                    mark(&entry?.path(), q, op)?
                }
            }
            Ok(())
        }
        mark(&proposed, &q, &op)?;
    }
    let same = review.name == suggested;
    let key = path_text(path)?;
    // Extract must never replace the selected archive itself, including a hardlink alias.
    let own = child_pin(&dir, &name(&suggested)?)?.is_some_and(|p| p.same(w.pin));
    if !same || own {
        policy = Default::default()
    } else {
        if let Some(choice) = policy.items.remove(key) {
            policy.items.clear();
            policy.items.insert(path_text(&proposed)?.into(), choice);
        }
        if let Some(choice) = policy.inside_items.remove(key) {
            policy.inside_items.clear();
            policy
                .inside_items
                .insert(path_text(&proposed)?.into(), choice);
        }
    }
    if suggested == "." || suggested == ".." {
        return Err(corrupted().into());
    }
    let held = same.then_some(destination);
    let stamp = fingerprint(&ready, &name(&suggested)?)?;
    Ok(PreparedArchive {
        stage,
        base,
        proposed,
        inputs: vec![w],
        held,
        stamp,
        policy,
        mode: "extract",
        skipped,
        links,
        op,
    })
}

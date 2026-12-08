use amplefile_core::{Registry, refresh_smart_search, set_smart_search_enabled, smart_search};
use std::{fs, io, path::Path, time::Instant};

const FILES: usize = 10_001;

fn prepare(folder: &Path) -> io::Result<()> {
    fs::create_dir(folder)?;
    let seed = folder.join("seed.txt");
    fs::write(
        &seed,
        "Independent first index sample for observing directory enumeration and database work",
    )?;
    for group in 0..50 {
        let dir = folder.join(format!("group-{group:02}"));
        fs::create_dir(&dir)?;
        // Keep one independent file per group so replacing it during the
        // incremental pass leaves the shared inode's change time alone.
        fs::copy(&seed, dir.join("notes-000.txt"))?;
        for file in 1..200 {
            fs::hard_link(&seed, dir.join(format!("notes-{file:03}.txt")))?;
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let folder = std::path::PathBuf::from(args.next().expect("fixture folder"));
    let mode = args.next().expect("prepare, configure, measure, or first");
    if mode == "prepare" {
        return prepare(&folder);
    }
    let state = std::path::PathBuf::from(args.next().expect("disposable profile"));
    if mode == "configure" {
        let registered = Registry::connect(&state, &folder)?;
        set_smart_search_enabled(&state, &registered, true)?;
        return Ok(());
    }
    assert!(mode == "measure" || mode == "first");
    let registered = Registry::load(&state)?.folders()[0].clone();
    let start = Instant::now();
    let result = refresh_smart_search(&state, &registered)?;
    let first_ms = start.elapsed().as_secs_f64() * 1000.;
    assert_eq!(result.files, Some(FILES));
    if mode == "first" {
        println!("{first_ms:.3}");
        return Ok(());
    }
    for group in 0..50 {
        let dir = folder.join(format!("group-{group:02}"));
        fs::remove_file(dir.join("notes-000.txt"))?;
        fs::write(
            dir.join("replacement.txt"),
            "Cyclamen replacement for incremental indexing.",
        )?;
    }
    let start = Instant::now();
    let result = refresh_smart_search(&state, &registered)?;
    let incremental_ms = start.elapsed().as_secs_f64() * 1000.;
    assert_eq!(result.files, Some(FILES));

    let mut samples = Vec::new();
    for _ in 0..15 {
        let start = Instant::now();
        let result = smart_search(&state, &registered, "cyclamen replacement", 8)?;
        samples.push(start.elapsed());
        assert!(!result.hits.is_empty());
        assert!(result.hits.iter().all(|hit| {
            hit.fresh
                && hit
                    .path
                    .as_deref()
                    .is_some_and(|p| p.ends_with("/replacement.txt"))
        }));
    }
    samples.sort_unstable();
    let search_ms = samples[samples.len() / 2].as_secs_f64() * 1000.;
    println!("{first_ms:.3} {incremental_ms:.3} {search_ms:.3}");
    Ok(())
}

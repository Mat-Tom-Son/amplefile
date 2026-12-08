use amplefile_core::{Registry, refresh_smart_search, set_smart_search_enabled};
use std::{fs, io, path::PathBuf, time::Instant};

fn main() -> io::Result<()> {
    let base = PathBuf::from(std::env::args_os().nth(1).expect("fixture directory"));
    fs::create_dir(&base)?;
    let folder = base.join("folder");
    fs::create_dir(&folder)?;
    let seed = folder.join("seed.txt");
    fs::write(
        &seed,
        "Independent first index sample for observing directory enumeration and database work",
    )?;
    for group in 0..50 {
        let dir = folder.join(format!("group-{group:02}"));
        fs::create_dir(&dir)?;
        for file in 0..200 {
            fs::hard_link(&seed, dir.join(format!("notes-{file:03}.txt")))?;
        }
    }
    let state = base.join("profile");
    let registered = Registry::connect(&state, &folder)?;
    set_smart_search_enabled(&state, &registered, true)?;
    let start = Instant::now();
    let result = refresh_smart_search(&state, &registered)?;
    assert_eq!(result.files, Some(10_001));
    println!("{} ms", start.elapsed().as_millis());
    Ok(())
}

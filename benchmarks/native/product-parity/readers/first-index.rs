//! Build this disposable driver against the baseline and candidate core rlibs.
use amplefile_core::{Registry, refresh_smart_search, set_smart_search_enabled};
use std::{fs, path::PathBuf, time::Instant};

fn main() {
    let mut args = std::env::args_os().skip(1).map(PathBuf::from);
    let fixtures = args.next().expect("fixture directory");
    let scratch = args.next().expect("fresh scratch directory");
    let root = scratch.join("folder");
    let state = scratch.join("state");
    fs::create_dir_all(&root).unwrap();
    for file in fs::read_dir(fixtures).unwrap() {
        let file = file.unwrap();
        fs::copy(file.path(), root.join(file.file_name())).unwrap();
    }
    for i in 0..1000 {
        fs::write(
            root.join(format!("notes-{i}.md")),
            format!("# Field notes {i}\n\nNotes for the survey and follow-up."),
        )
        .unwrap();
    }
    let folder = Registry::connect(&state, &root).unwrap();
    set_smart_search_enabled(&state, &folder, true).unwrap();
    let start = Instant::now();
    let result = refresh_smart_search(&state, &folder).unwrap();
    println!("{:.3} ms {result:?}", start.elapsed().as_secs_f64() * 1000.);
}

//! Check installed harnesses without starting a model turn or printing account details.
use amplefile_engine::{Engine, Harness};
use std::{env, io};
fn main() -> io::Result<()> {
    let profile = tempfile::tempdir()?;
    let engine = Engine::open(profile.path())?;
    if env::args().nth(1).as_deref() == Some("--models") {
        for provider in engine.model_catalog(true) {
            println!("{}", serde_json::to_string(&provider)?);
        }
        return Ok(());
    }
    let selected = env::args()
        .skip(1)
        .map(|s| s.parse())
        .collect::<io::Result<Vec<Harness>>>()?;
    for harness in if selected.is_empty() {
        &Harness::ALL[..]
    } else {
        &selected[..]
    } {
        let status = engine.probe(*harness);
        println!("{}", serde_json::to_string(&status)?);
    }
    Ok(())
}

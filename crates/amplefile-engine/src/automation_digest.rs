//! Canonical bytes for the released Automation authority contract.
use crate::invalid;
use icu_collator::{Collator, CollatorBorrowed, options::CollatorOptions};
use icu_locale_core::locale;
use serde_json::{Number, Value};
use sha2::{Digest, Sha256};
use std::{io, sync::LazyLock};

static ENGLISH: LazyLock<Result<CollatorBorrowed<'static>, String>> = LazyLock::new(|| {
    Collator::try_new(locale!("en-US").into(), CollatorOptions::default())
        .map_err(|error| error.to_string())
});

pub(crate) fn digest(value: &Value) -> crate::EngineResult<String> {
    let collator = ENGLISH.as_ref().map_err(invalid)?;
    let mut text = String::new();
    write_value(value, collator, &mut text)?;
    Ok(format!("{:x}", Sha256::digest(text)))
}

fn write_value(
    value: &Value,
    collator: &CollatorBorrowed<'_>,
    out: &mut String,
) -> crate::EngineResult<()> {
    match value {
        Value::Object(object) => {
            let mut pairs: Vec<_> = object.iter().collect();
            pairs.sort_by(|(left, _), (right, _)| collator.compare(left, right));
            out.push('{');
            for (index, (key, value)) in pairs.into_iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key)?);
                out.push(':');
                write_value(value, collator, out)?;
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index != 0 {
                    out.push(',');
                }
                write_value(item, collator, out)?;
            }
            out.push(']');
        }
        Value::Number(number) => write_number(number, out)?,
        _ => out.push_str(&serde_json::to_string(value)?),
    }
    Ok(())
}

fn write_number(value: &Number, out: &mut String) -> crate::EngineResult<()> {
    let value = value
        .as_f64()
        .filter(|n| n.is_finite())
        .ok_or_else(|| invalid("Digest input contains a non-finite number."))?;
    if value == 0.0 {
        out.push('0');
        return Ok(());
    }
    if value.is_sign_negative() {
        out.push('-');
    }

    // Use the shortest round-trippable digits for a JavaScript Number, then
    // spell the decimal or exponent the way JSON.stringify does.
    let shortest = serde_json::to_string(&value.abs())?;
    let (mantissa, exponent) = match shortest.split_once('e') {
        Some((mantissa, exponent)) => {
            (mantissa, exponent.parse::<i32>().map_err(io::Error::other)?)
        }
        None => (shortest.as_str(), 0),
    };
    let dot = mantissa.find('.').unwrap_or(mantissa.len());
    let digits: String = mantissa.chars().filter(|&digit| digit != '.').collect();
    let significant = digits.trim_start_matches('0');
    let decimal = dot as i32 + exponent - (digits.len() - significant.len()) as i32;
    let significant = significant.trim_end_matches('0');

    match decimal {
        1..=21 => {
            let split = decimal as usize;
            if split >= significant.len() {
                out.push_str(significant);
                out.extend(std::iter::repeat_n('0', split - significant.len()));
            } else {
                out.push_str(&significant[..split]);
                out.push('.');
                out.push_str(&significant[split..]);
            }
        }
        -5..=0 => {
            out.push_str("0.");
            out.extend(std::iter::repeat_n('0', (-decimal) as usize));
            out.push_str(significant);
        }
        _ => {
            out.push_str(&significant[..1]);
            if significant.len() > 1 {
                out.push('.');
                out.push_str(&significant[1..]);
            }
            out.push('e');
            if decimal > 0 {
                out.push('+');
            }
            out.push_str(&(decimal - 1).to_string());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn digest_matches_linux_0_4_1_vectors() -> io::Result<()> {
        let vectors = [
            (
                r#"{"Title":"first","title":"second","TITLE":"third"}"#,
                "3109829abf4da7edc2e1d3dfb5734d9829ae6b5dc75dc7d4be9be29f81ba47c5",
            ),
            (
                r#"{"a1":true,"a_b":false,"Z":null,"10":"ten","2":"two"}"#,
                "22de6d064c10d4da0a508b530b96dfe98965198d838677b1a2531c777064dcb1",
            ),
            (
                r#"{"numbers":[1.0,-0.0,10.25,0.000001,0.0000001,1e21,1e20,120000,1e-19,9007199254740993,1.0000000000000001e18,1.7e308,5e-324]}"#,
                "d2f7e952580c7c203238900bdb642d3ecc16b22a6c58e1e2d3c917e69bb57d70",
            ),
            (
                r#"{"z":{"é":"accent","a_b":["line\ntext",true],"a1":"value"},"A":"upper","a":"lower"}"#,
                "be41cdaa0d904d06caf759683c48d9efe878efbda32d178755de984cc5b131de",
            ),
        ];
        for (input, expected) in vectors {
            let value = serde_json::from_str(input)?;
            let mut serialized = String::new();
            write_value(&value, ENGLISH.as_ref().unwrap(), &mut serialized)?;
            assert_eq!(digest(&value)?, expected, "{input} => {serialized}");
        }
        Ok(())
    }

    #[test]
    fn released_authority_store_verifies_and_runs_without_resaving_its_grant() -> io::Result<()> {
        use crate::{Automations, Engine, Uuid};
        use amplefile_core::Registry;
        use std::{
            fs, thread,
            time::{Duration, Instant},
        };

        let temp = tempfile::tempdir()?;
        let state = temp.path().join("profile");
        let release = include_bytes!("../tests/fixtures/linux-0.4.1-automations.json");
        let stored: Value = serde_json::from_slice(release)?;
        let row = &stored["automations"][0];
        let step = &row["declaration"]["steps"][0];
        let register = |name, id: &Value| -> io::Result<_> {
            let path = temp.path().join(name);
            let metadata = path.join(".amplefile");
            fs::create_dir_all(&metadata)?;
            fs::write(
                metadata.join("connected-folder.json"),
                serde_json::to_vec(&serde_json::json!({
                    "version":1, "id":id, "name":name,
                    "createdAt":"2026-12-01T00:00:00.000Z", "updatedAt":"2026-12-01T00:00:00.000Z"
                }))?,
            )?;
            let folder = Registry::connect(&state, &path)?;
            assert_eq!(folder.id, id.as_str().unwrap());
            Ok(path)
        };
        let source = register("Source", &step["fromConnectedFolder"])?;
        let destination = register("Destination", &step["toConnectedFolder"])?;
        fs::write(source.join("notes.txt"), b"copied under released authority")?;
        fs::create_dir_all(state.join("automations"))?;
        let path = state.join("automations/automations.json");
        fs::write(&path, release)?;
        let engine = Engine::open_with_programs(&state, Default::default())?;
        let service = Automations::open(&state, engine)?;
        let id = row["declaration"]["id"].as_str().unwrap();
        assert_eq!(service.show(id)?["digest"], row["digest"]);
        assert_eq!(fs::read(&path)?, release);
        let accepted = service.run(Uuid::new_v4(), "cli", id)?;
        assert_eq!(accepted["digest"], row["digest"]);
        let run = accepted["runId"].as_str().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while service.run_status(run)?["outcome"] == "accepted" {
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(service.run_status(run)?["outcome"], "succeeded");
        assert_eq!(
            fs::read(destination.join("Inbox/notes.txt"))?,
            b"copied under released authority"
        );
        Ok(())
    }
}

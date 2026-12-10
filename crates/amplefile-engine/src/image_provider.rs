//! Released machine-wide image choices and the providers' own HTTPS APIs.
use crate::{Engine, Harness, image_keyring, invalid, lock};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs,
    io::{self},
    path::Path,
    sync::OnceLock,
    time::Duration,
};

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct ImageModelChoice {
    pub provider: String,
    pub id: String,
}

const DIRECT: &[(&str, &str, &str)] = &[
    ("openai", "gpt-image-2", "GPT Image 2"),
    ("openai", "gpt-image-2.5-flare", "GPT Image 2.5 Flare"),
    ("openai", "gpt-image-2.5-sunburst", "GPT Image 2.5 Sunburst"),
    ("openai", "gpt-image-1-mini", "GPT Image 1 Mini"),
    ("openai", "gpt-image-1", "GPT Image 1"),
    (
        "google",
        "gemini-3.1-flash-image",
        "Nano Banana 2 (Gemini 3.1 Flash Image)",
    ),
    (
        "google",
        "gemini-3.1-flash-lite-image",
        "Nano Banana 2 Lite (Gemini 3.1 Flash Lite Image)",
    ),
    (
        "google",
        "gemini-3-pro-image",
        "Nano Banana Pro (Gemini 3 Pro Image)",
    ),
    ("google", "gemini-nano-banana-2.1", "Nano Banana 2.1"),
    (
        "google",
        "gemini-2.5-flash-image",
        "Nano Banana (Gemini 2.5 Flash Image)",
    ),
];
fn provider_name(id: &str) -> crate::EngineResult<&'static str> {
    match id {
        "openai" => Ok("OpenAI"),
        "google" => Ok("Google"),
        _ => Err(invalid("Choose Google or OpenAI.").into()),
    }
}
fn configured(state: &Path, provider: &str) -> crate::EngineResult<(bool, bool)> {
    match image_keyring::configured(state, provider)? {
        Some(status) => Ok(status),
        None => crate::image_key_migration::status(state, provider),
    }
}
fn selected(state: &Path) -> crate::EngineResult<Option<ImageModelChoice>> {
    match fs::read(state.join("image-model.json")) {
        Ok(bytes) => {
            let record = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
            Ok((record["version"] == 1)
                .then(|| serde_json::from_value(record["model"].clone()).ok())
                .flatten())
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
impl Engine {
    pub fn image_settings(&self) -> crate::EngineResult<Value> {
        let codex = self
            .model_catalog(false)
            .iter()
            .any(|h| h.status.harness == Harness::Codex && h.ready());
        let state = &self.inner.store.base;
        let mut providers = Vec::new();
        let mut models = Vec::new();
        if codex {
            models.push(json!({
                "provider": "codex",
                "providerName": "Codex",
                "id": "codex",
                "name": "Codex · ChatGPT sign-in"
            }));
        }
        for provider in ["google", "openai"] {
            let revision = image_keyring::revision(state, provider)?;
            let (ready, reentry) = configured(state, provider)?;
            providers.push(json!({
                "id": provider,
                "name": provider_name(provider)?,
                "configured": ready,
                "requiresReentry": reentry,
                "previousReleaseKeyRetained": crate::image_key_migration::retained_release_key(state, provider),
                "revision": revision,
            }));
            if ready {
                for &(p, id, name) in DIRECT.iter().filter(|(p, _, _)| *p == provider) {
                    models.push(
                        json!({"provider":p,"providerName":provider_name(p)?,"id":id,"name":name}),
                    );
                }
            }
        }
        let preference = selected(state)?;
        let available = preference.as_ref().is_none_or(|v| {
            models
                .iter()
                .any(|m| m["id"] == v.id && m["provider"] == v.provider)
        });
        let auto = [
            "gemini-3.1-flash-image",
            "gpt-image-2",
            "gemini-2.5-flash-image",
            "gpt-image-1-mini",
            "codex",
        ]
        .iter()
        .find_map(|id| models.iter().find(|m| m["id"] == *id));
        Ok(json!({
            "providers": providers,
            "models": models,
            "selected": preference,
            "selectedAvailable": available,
            "automatic": auto
        }))
    }
    pub fn set_image_model(&self, model: Option<ImageModelChoice>) -> crate::EngineResult<()> {
        if let Some(choice) = model.as_ref()
            && !self.image_settings()?["models"]
                .as_array()
                .is_some_and(|v| {
                    v.iter()
                        .any(|m| m["id"] == choice.id && m["provider"] == choice.provider)
                })
        {
            return Err(invalid("Choose an available image model.").into());
        }
        let now = chrono::DateTime::<chrono::Utc>::from(std::time::SystemTime::now())
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let mut doc = json!({"version":1,"updatedAt":now});
        if let Some(choice) = model {
            doc["model"] = json!(choice)
        }
        crate::store::atomic(
            &self.inner.store.base.join("image-model.json"),
            &serde_json::to_vec(&doc)?,
        )
        .map_err(Into::into)
    }
    pub fn migrate_image_provider_key(&self, provider: &str) -> crate::EngineResult<bool> {
        provider_name(provider)?;
        if amplefile_core::identity::RELEASED_LINUX {
            return Ok(false);
        }
        let _io = lock(&self.inner.image_key_io);
        let state = &self.inner.store.base;
        let path = image_keyring::marker(state, provider);
        if path.try_exists()? {
            return Ok(false);
        }
        let Some(key) = crate::image_key_migration::read(state, provider)? else {
            return Ok(false);
        };
        save_migrated_key(state, provider, &key)?;
        lock(&self.inner.image_keys).remove(provider);
        Ok(true)
    }

    pub(super) fn key_for_picture(
        &self,
        provider: &str,
    ) -> crate::EngineResult<Option<zeroize::Zeroizing<String>>> {
        let _io = lock(&self.inner.image_key_io);
        let state = &self.inner.store.base;
        if let Some(key) = lock(&self.inner.image_keys).get(provider).cloned() {
            return Ok(Some(key));
        }
        if image_keyring::slot(state, provider)?.is_some() {
            return image_keyring::get(state, provider);
        }
        let key = crate::image_key_migration::read(state, provider)?;
        if !amplefile_core::identity::RELEASED_LINUX
            && let Some(key) = &key
            && save_migrated_key(state, provider, key).is_err()
        {
            // An unavailable secret store need not discard the already unlocked key.
            lock(&self.inner.image_keys).insert(provider.to_owned(), key.clone());
        }
        Ok(key)
    }

    pub fn set_image_provider_key(
        &self,
        provider: &str,
        key: Option<&str>,
    ) -> crate::EngineResult<()> {
        self.change_image_provider_key(provider, key, None)
            .map(|_| ())
    }

    pub fn change_image_provider_key(
        &self,
        provider: &str,
        key: Option<&str>,
        expected_revision: Option<&str>,
    ) -> crate::EngineResult<bool> {
        provider_name(provider)?;
        let key = key.map(str::trim);
        if key.is_some_and(|v| v.is_empty() || v.len() > 8192 || v.chars().any(char::is_control)) {
            return Err(invalid("Enter a valid API key.").into());
        }
        let _io = lock(&self.inner.image_key_io);
        let base = &self.inner.store.base;
        if let Some(expected) = expected_revision
            && image_keyring::revision(base, provider)? != expected
        {
            return Ok(false);
        }
        image_keyring::set(base, provider, key)?;
        if key.is_some()
            && let Err(error) = crate::image_key_migration::supersede(base, provider)
        {
            eprintln!("Could not mark old copied image-provider records as superseded: {error}");
        }
        lock(&self.inner.image_keys).remove(provider);
        Ok(true)
    }
    pub(super) fn picture_model(&self, requested: &Value) -> crate::EngineResult<Value> {
        let settings = self.image_settings()?;
        let choice = if requested.is_object() {
            requested
        } else if settings["selectedAvailable"] == true && settings["selected"].is_object() {
            &settings["selected"]
        } else {
            &settings["automatic"]
        };
        if let Some(model) = settings["models"].as_array().and_then(|models| {
            models
                .iter()
                .find(|m| m["provider"] == choice["provider"] && m["id"] == choice["id"])
        }) {
            return Ok(model.clone());
        }
        if requested["provider"] == "codex" && requested["id"] == "codex" {
            return Err(invalid(
                "Codex is not ready to make pictures. Leave the model out to use another, or ask the person to sign in to Codex in Settings → AI Providers.",
            ).into());
        }
        if let (Some(provider), Some(id)) =
            (requested["provider"].as_str(), requested["id"].as_str())
        {
            return Err(invalid(format!(
                "{id} ({provider}) is not an available image model. Leave the model out to use one that is, or add its provider's API key in Settings → AI Providers."
            )).into());
        }
        Err(invalid(
            "No picture maker is set up. If you have a picture tool of your own, make the picture with that. Otherwise tell the person that pictures need Codex signed in (Settings → AI Providers → AI Agent Apps) or an OpenAI or Google API key (Settings → AI Providers → Image Providers).",
        ).into())
    }
    pub(super) fn direct_picture(
        &self,
        task: crate::Uuid,
        model: &Value,
        prompt: &str,
        shape: &str,
    ) -> crate::EngineResult<Vec<u8>> {
        let provider = model["provider"].as_str().unwrap_or("");
        provider_name(provider)?;
        let endpoint = if provider == "google" {
            "https://generativelanguage.googleapis.com/v1beta/interactions"
        } else {
            "https://api.openai.com/v1/images/generations"
        };
        let key = self
            .key_for_picture(provider)?
            .ok_or_else(|| invalid("Enter the provider key in Settings → AI Providers."))?;
        let cancelled = lock(&self.inner.state)
            .active
            .get(&task)
            .ok_or_else(crate::requests::missing)?
            .cancelled
            .clone();
        generate(
            endpoint,
            provider,
            model["id"]
                .as_str()
                .ok_or_else(|| invalid("Unknown image model."))?,
            prompt,
            shape,
            &key,
            Some(&cancelled),
        )
    }
}
fn save_migrated_key(state: &Path, provider: &str, key: &str) -> crate::EngineResult<()> {
    image_keyring::set(state, provider, Some(key))
}

struct ImageTransport {
    runtime: tokio::runtime::Runtime,
    http: zed_reqwest::Client,
}

fn image_transport() -> crate::EngineResult<&'static ImageTransport> {
    static TRANSPORT: OnceLock<io::Result<ImageTransport>> = OnceLock::new();
    TRANSPORT
        .get_or_init(|| {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(1)
                .enable_all()
                .thread_name("amplefile-image-http")
                .build()?;
            let http = {
                let _runtime = runtime.enter();
                zed_reqwest::Client::builder()
                    .redirect_policy(zed_reqwest::redirect::Policy::none())
                    .connect_timeout(Duration::from_secs(15))
                    .build()
                    .map_err(|_| {
                        io::Error::other("Could not initialize the image provider connection.")
                    })?
            };
            Ok(ImageTransport { runtime, http })
        })
        .as_ref()
        .map_err(|error| io::Error::new(error.kind(), error.to_string()))
        .map_err(Into::into)
}

fn generate(
    endpoint: &str,
    provider: &str,
    model: &str,
    prompt: &str,
    shape: &str,
    key: &str,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> crate::EngineResult<Vec<u8>> {
    use std::sync::atomic::Ordering;
    let transport = image_transport()?;
    transport.runtime.block_on(async {
        let transaction = generate_http(
            &transport.http,
            endpoint,
            provider,
            model,
            prompt,
            shape,
            key,
        );
        let Some(cancelled) = cancelled else {
            return transaction.await;
        };
        let stopped = async {
            while !cancelled.load(Ordering::Acquire) {
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
        };
        tokio::select! {biased;
            _=stopped=>Err(crate::EngineError::with_kind(io::ErrorKind::Interrupted,"Image generation stopped.")),
            result=transaction=>result,
        }
    })
}
async fn generate_http(
    http: &zed_reqwest::Client,
    endpoint: &str,
    provider: &str,
    model: &str,
    prompt: &str,
    shape: &str,
    key: &str,
) -> crate::EngineResult<Vec<u8>> {
    let req = http
        .post(endpoint)
        .header("Content-Type", "application/json");
    let (request, body) = if provider == "openai" {
        let size = match shape {
            "wide" if model.starts_with("gpt-image-1") => "1536x1024",
            "wide" => "2048x864",
            "tall" => "1024x1536",
            _ => "1024x1024",
        };
        (
            req.header("Authorization", format!("Bearer {key}")),
            json!({"model":model,"prompt":prompt,"size":size,"n":1,"output_format":"png"}),
        )
    } else {
        let ratio = match shape {
            "wide" => "16:9",
            "tall" => "9:16",
            _ => "1:1",
        };
        (
            req.header("x-goog-api-key", key),
            json!({
                "model": model,
                "input": [
                    {
                        "type": "text",
                        "text": prompt
                    }
                ],
                "response_format": {
                    "type": "image",
                    "mime_type": "image/png",
                    "aspect_ratio": ratio
                }
            }),
        )
    };
    let mut response = request
        .body(serde_json::to_vec(&body)?)
        .send()
        .await
        .map_err(|_| io::Error::other("Could not reach the image provider."))?;
    if !response.status().is_success() {
        let status = response.status().as_u16();
        let recovery = match status {
            401 => "Update the API key in Settings → AI Providers.",
            403 => "Check that the provider account has access to this image model.",
            429 => "Check the provider account’s quota and try again later.",
            400 => "Revise the image description and try again.",
            _ => "Try again later.",
        };
        let model_name = DIRECT
            .iter()
            .find(|&&(p, id, _)| (p, id) == (provider, model))
            .map_or(model, |&(_, _, name)| name);
        return Err(crate::EngineError::failure(format!(
            "{model_name} refused the request (HTTP {status}). {recovery}"
        )));
    }
    const LIMIT: usize = 71 * 1024 * 1024;
    let mut data = Vec::new();
    while let Some(part) = response
        .chunk()
        .await
        .map_err(|_| io::Error::other("The image provider connection closed."))?
    {
        if data.len().saturating_add(part.len()) > LIMIT {
            return Err(invalid("The picture response exceeds the size limit.").into());
        }
        data.extend_from_slice(&part);
    }
    let result: Value = serde_json::from_slice(&data)
        .map_err(|_| invalid("The image provider returned an unreadable response."))?;
    let image = if provider == "openai" {
        result["data"]
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|i| i["b64_json"].as_str())
    } else {
        result["steps"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|s| s["content"].as_array().into_iter().flatten())
            .find(|s| s["type"] == "image")
            .and_then(|s| s["data"].as_str())
            .or_else(|| result["output_image"]["data"].as_str())
    }
    .filter(|s| !s.is_empty())
    .ok_or_else(|| invalid("The provider returned no picture."))?;
    STANDARD
        .decode(image)
        .map_err(|_| invalid("The provider returned an unreadable picture."))
        .map_err(Into::into)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Read, Write},
        net::TcpListener,
    };
    fn serve(
        provider: &'static str,
        status: u16,
        response: Value,
        expected_key: &'static str,
    ) -> (String, std::thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/image", listener.local_addr().unwrap());
        let handle = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream);
            let mut request = String::new();
            reader.read_line(&mut request).unwrap();
            assert_eq!(request, "POST /image HTTP/1.1\r\n");
            let mut headers = std::collections::HashMap::new();
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                let (k, v) = line.trim_end().split_once(": ").unwrap();
                headers.insert(k.to_ascii_lowercase(), v.to_string());
            }
            let mut bytes = vec![0; headers["content-length"].parse::<usize>().unwrap()];
            reader.read_exact(&mut bytes).unwrap();
            let body: Value = serde_json::from_slice(&bytes).unwrap();
            assert!(body.to_string().contains("synthetic drawing"));
            if provider == "openai" {
                assert_eq!(headers["authorization"], format!("Bearer {expected_key}"));
                assert_eq!(body["size"], "2048x864");
            } else {
                assert_eq!(headers["x-goog-api-key"], expected_key);
                assert_eq!(body["response_format"]["aspect_ratio"], "16:9");
            }
            let content = serde_json::to_string(&response).unwrap();
            write!(reader.get_mut(),"HTTP/1.1 {status} Fixture\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{content}",content.len()).unwrap();
        });
        (endpoint, handle)
    }
    #[cfg(target_os = "linux")]
    pub(crate) fn picture_with_wallet_key(key: &str, expected_key: &'static str) {
        let raw = STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=").unwrap();
        let (endpoint, server) = serve(
            "openai",
            200,
            json!({"data":[{"b64_json":STANDARD.encode(&raw)}]}),
            expected_key,
        );
        let output = generate(
            &endpoint,
            "openai",
            "gpt-image-2",
            "synthetic drawing",
            "wide",
            key,
            None,
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(output, raw);
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires the 0.4.1 desktop to save a synthetic key on a private session bus"]
    fn picture_with_key_saved_by_release() {
        assert_eq!(
            std::env::var("AMPLEFILE_PRIVATE_KEYRING_TEST").as_deref(),
            Ok("disposable-test")
        );
        image_keyring::assert_private_test_bus();
        let fixture =
            std::path::PathBuf::from(std::env::var_os("AMPLEFILE_KEYRING_TEST_DIR").unwrap());
        let profile = fixture.join("profile");
        let primary = profile.join("secure-settings/openai.bin");
        let backup = profile.join("secure-settings/openai.bin.bak");
        let record = fs::read(&primary).unwrap();
        assert!(record.starts_with(b"v11"));
        assert_eq!(record, fs::read(&backup).unwrap());
        let expect_wallet =
            std::env::var("AMPLEFILE_RELEASED_KEY_BACKEND").as_deref() == Ok("kwallet6");
        image_keyring::assert_released_key_backend(expect_wallet);

        let engine =
            Engine::open_with_programs(&profile, std::collections::HashMap::new()).unwrap();
        let key = engine
            .key_for_picture("openai")
            .unwrap()
            .expect("inherited key");
        picture_with_wallet_key(&key, "af-synthetic-release-key");
        assert_eq!(fs::read(primary).unwrap(), record);
        assert_eq!(fs::read(backup).unwrap(), record);
        engine.shutdown();
    }
    #[test]
    fn provider_protocols_check_headers_shape_size_and_do_not_echo_key() {
        let raw=STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=").unwrap();
        for (p, model, response) in [
            (
                "openai",
                "gpt-image-2",
                json!({"data":[{"b64_json":STANDARD.encode(&raw)}]}),
            ),
            (
                "google",
                "gemini-3.1-flash-image",
                json!({"steps":[{"content":[{"type":"image","data":STANDARD.encode(&raw)}]}]}),
            ),
            (
                "google",
                "gemini-3.1-flash-image",
                json!({"output_image":{"data":STANDARD.encode(&raw)}}),
            ),
        ] {
            let (url, server) = serve(p, 200, response, "private-fixture");
            let image = generate(
                &url,
                p,
                model,
                "synthetic drawing",
                "wide",
                "private-fixture",
                None,
            )
            .unwrap();
            server.join().unwrap();
            assert_eq!(image, raw);
            let temp = tempfile::tempdir().unwrap();
            let image = crate::generated_image::save(temp.path(), &image, "test").unwrap();
            assert_eq!(image.width, Some(1));
        }
        for (status, recovery) in [
            (401, "Update the API key in Settings → AI Providers."),
            (
                403,
                "Check that the provider account has access to this image model.",
            ),
            (
                429,
                "Check the provider account’s quota and try again later.",
            ),
            (400, "Revise the image description and try again."),
        ] {
            let (url, server) = serve(
                "openai",
                status,
                json!({"error":"private-fixture"}),
                "private-fixture",
            );
            let error = generate(
                &url,
                "openai",
                "gpt-image-2",
                "synthetic drawing",
                "wide",
                "private-fixture",
                None,
            )
            .unwrap_err()
            .to_string();
            server.join().unwrap();
            assert_eq!(
                error,
                format!("GPT Image 2 refused the request (HTTP {status}). {recovery}")
            );
        }
    }
    #[test]
    fn damaged_preference_leaves_automatic_and_model_refusals_available() {
        let scratch = tempfile::tempdir().unwrap();
        let engine = Engine::open_with_programs(scratch.path(), Default::default()).unwrap();
        let state = &engine.inner.store.base;
        for damaged in [
            b"{broken".as_slice(),
            br#"{"version":1,"model":{"provider":1,"id":"x"}}"#,
        ] {
            fs::write(state.join("image-model.json"), damaged).unwrap();
            assert!(engine.image_settings().unwrap()["selected"].is_null());
        }
        // The explicit model setting is read on every request and unknown models
        // have different recovery guidance than an unavailable Codex route.
        let absent = engine
            .picture_model(&json!({"provider":"google","id":"missing"}))
            .unwrap_err();
        assert!(
            absent
                .to_string()
                .starts_with("missing (google) is not an available image model.")
        );
    }

    #[test]
    fn cancelling_a_picture_closes_the_inflight_provider_socket() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let endpoint = format!("http://{}/image", listener.local_addr().unwrap());
        let (sent, started) = mpsc::channel();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut req = BufReader::new(stream);
            let mut length = 0;
            loop {
                let mut line = String::new();
                req.read_line(&mut line).unwrap();
                if line.trim().is_empty() {
                    break;
                }
                if let Some((_, n)) = line
                    .to_ascii_lowercase()
                    .strip_prefix("content-length")
                    .and_then(|s| s.split_once(':'))
                {
                    length = n.trim().parse::<usize>().unwrap();
                }
            }
            req.read_exact(&mut vec![0; length]).unwrap();
            req.get_mut().write_all(b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 1000\r\n\r\n{").unwrap();
            sent.send(()).unwrap();
            let mut check = [0u8; 1];
            assert!(
                matches!(req.read(&mut check), Ok(0)),
                "A cancelled provider request left its socket connected."
            );
        });
        let cancelled = Arc::new(AtomicBool::new(false));
        let signal = cancelled.clone();
        let work = std::thread::spawn(move || {
            generate(
                &endpoint,
                "google",
                "gemini-3.1-flash-image",
                "synthetic drawing",
                "wide",
                "private-fixture",
                Some(&signal),
            )
        });
        started.recv_timeout(Duration::from_secs(5)).unwrap();
        let at = std::time::Instant::now();
        cancelled.store(true, Ordering::Release);
        assert_eq!(
            work.join().unwrap().unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
        server.join().unwrap();
        assert!(at.elapsed() < Duration::from_secs(2));
    }
    #[test]
    fn release_preference_and_legacy_ciphertext_are_preserved() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path();
        let secure = state.join("secure-settings");
        fs::create_dir(&secure).unwrap();
        fs::write(
            secure.join("google.bin.bak"),
            b"synthetic encrypted legacy data",
        )
        .unwrap();
        fs::write(state.join("image-model.json"),br#"{"version":1,"model":{"provider":"google","id":"gemini-3-pro-image"},"updatedAt":"2026-11-30T15:00:00Z"}"#).unwrap();
        assert_eq!(configured(state, "google").unwrap(), (false, false));
        assert_eq!(selected(state).unwrap().unwrap().id, "gemini-3-pro-image");
        assert_eq!(
            fs::read(secure.join("google.bin.bak")).unwrap(),
            b"synthetic encrypted legacy data"
        );
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn image_keys_use_a_private_gnome_keyring() -> io::Result<()> {
        let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../benchmarks/native/engine/qualify-image-keyring.sh");
        let result = std::process::Command::new("/bin/bash")
            .arg(script)
            .arg("--v11-fixture")
            .arg(std::env::current_exe()?)
            .output()?;
        assert!(
            result.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&result.stdout),
            String::from_utf8_lossy(&result.stderr)
        );
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "started before the private driver seeds the Safe Storage password"]
    fn unseeded_release_key_stays_on_disk() {
        image_keyring::assert_private_test_bus();
        let fixture =
            std::path::PathBuf::from(std::env::var_os("AMPLEFILE_KEYRING_TEST_DIR").unwrap());
        let state = fixture.join("profile").canonicalize().unwrap();
        let secure = state.join("secure-settings");
        fs::create_dir(&secure).unwrap();
        let record = secure.join("google.bin");
        let cipher = fs::read(state.join("record.bin")).unwrap();
        fs::write(&record, &cipher).unwrap();
        assert_eq!(configured(&state, "google").unwrap(), (false, false));
        assert!(
            crate::image_key_migration::read(&state, "google")
                .unwrap()
                .is_none()
        );
        assert_eq!(fs::read(&record).unwrap(), cipher);
        assert_eq!(fs::read_dir(&secure).unwrap().count(), 1);
        fs::remove_dir_all(secure).unwrap();
    }

    #[test]
    #[ignore = "requires a fresh private D-Bus session and disposable unlocked GNOME keyring"]
    fn private_keyring_and_selection() {
        assert_eq!(
            std::env::var("AMPLEFILE_PRIVATE_KEYRING_TEST").as_deref(),
            Ok("disposable-test")
        );
        #[cfg(target_os = "linux")]
        image_keyring::assert_private_test_bus();
        #[cfg(target_os = "linux")]
        if std::env::var("AMPLEFILE_TEST_RELEASED_KWALLET").as_deref() == Ok("kwallet6") {
            image_keyring::seed_test_wallet().unwrap();
        }
        let home =
            std::path::PathBuf::from(std::env::var_os("AMPLEFILE_KEYRING_TEST_DIR").unwrap());
        let state = home.join("profile").canonicalize().unwrap();
        let engine = Engine::open_with_programs(&state, std::collections::HashMap::new()).unwrap();
        let secure = state.join("secure-settings");
        fs::create_dir(&secure).unwrap();
        let fixture_path = std::env::var_os("AMPLEFILE_TEST_RELEASED_IMAGE_RECORD")
            .expect("A private released Electron record is required.");
        let fixture = fs::read(&fixture_path).unwrap();
        fs::write(secure.join("google.bin"), b"invalid primary").unwrap();
        fs::write(secure.join("google.bin.bak"), &fixture).unwrap();
        assert!(engine.migrate_image_provider_key("google").unwrap());
        assert!(!engine.migrate_image_provider_key("google").unwrap());
        assert_eq!(
            image_keyring::get(&engine.inner.store.base, "google")
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some("af-synthetic-release-key")
        );
        let key = engine.key_for_picture("google").unwrap().unwrap();
        let picture = STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=").unwrap();
        let (endpoint, server) = serve(
            "google",
            200,
            json!({"output_image":{"data":STANDARD.encode(&picture)}}),
            "af-synthetic-release-key",
        );
        let produced = generate(
            &endpoint,
            "google",
            "gemini-3.1-flash-image",
            "synthetic drawing",
            "wide",
            &key,
            None,
        )
        .unwrap();
        server.join().unwrap();
        assert_eq!(produced, picture);
        assert_eq!(fs::read(secure.join("google.bin.bak")).unwrap(), fixture);
        engine.set_image_provider_key("google", None).unwrap();
        assert_eq!(fs::read(secure.join("google.bin.bak")).unwrap(), fixture);
        assert!(engine.key_for_picture("google").unwrap().is_none());
        // A correctly shaped ciphertext with the wrong key requires re-entry.
        let mut unreadable = b"v11".to_vec();
        unreadable.extend_from_slice(&[0; 16]);
        fs::write(secure.join("openai.bin"), &unreadable).unwrap();
        let status = engine.image_settings().unwrap();
        assert_eq!(status["providers"][1]["configured"], false);
        assert_eq!(status["providers"][1]["requiresReentry"], true);
        assert!(secure.join("openai.bin").exists());
        assert!(engine.key_for_picture("openai").is_err());
        assert!(!secure.join("openai.bin").exists());
        let held = fs::read_dir(&secure)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("openai.bin.unreadable-")
            })
            .unwrap();
        assert_eq!(fs::read(&held).unwrap(), unreadable);
        assert_eq!(
            engine.image_settings().unwrap()["providers"][1]["requiresReentry"],
            true
        );
        let key = format!("af-synthetic-{}", crate::Uuid::new_v4());
        engine.set_image_provider_key("openai", Some(&key)).unwrap();
        assert!(!held.exists());
        let mut superseded = held.into_os_string();
        superseded.push(".superseded");
        assert_eq!(fs::read(superseded).unwrap(), unreadable);
        assert_eq!(
            image_keyring::get(&engine.inner.store.base, "openai")
                .unwrap()
                .as_deref()
                .map(String::as_str),
            Some(key.as_str())
        );
        let settings = engine.image_settings().unwrap();
        assert!(!settings.to_string().contains(&key));
        assert_eq!(settings["automatic"]["id"], "gpt-image-2");
        assert_eq!(settings["providers"][1]["requiresReentry"], false);
        engine
            .set_image_model(Some(ImageModelChoice {
                provider: "openai".into(),
                id: "gpt-image-1-mini".into(),
            }))
            .unwrap();
        assert_eq!(
            engine.picture_model(&Value::Null).unwrap()["id"],
            "gpt-image-1-mini"
        );
        engine.set_image_provider_key("openai", None).unwrap();
        assert_eq!(
            image_keyring::get(&engine.inner.store.base, "openai").unwrap(),
            None
        );
        assert_eq!(engine.image_settings().unwrap()["selectedAvailable"], false);
        assert!(
            !fs::read_to_string(image_keyring::marker(&state, "openai"))
                .unwrap()
                .contains(&key)
        );
        // The stable account is carried by the profile; the outside path can change.
        engine
            .set_image_provider_key("google", Some("move-fixture"))
            .unwrap();
        engine.shutdown();
        drop(engine);
        let moved = home.join("moved");
        let alias = home.join("alias");
        fs::rename(&state, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, &alias).unwrap();
        for path in [&moved, &alias] {
            assert_eq!(
                image_keyring::get(path, "google")
                    .unwrap()
                    .as_deref()
                    .map(String::as_str),
                Some("move-fixture")
            );
        }
        let copy_profile = |name| {
            let copy = home.join(name);
            assert!(
                std::process::Command::new("/usr/bin/cp")
                    .args(["-a", "--"])
                    .arg(&moved)
                    .arg(&copy)
                    .status()
                    .unwrap()
                    .success()
            );
            copy
        };
        let assert_original = || {
            assert_eq!(
                image_keyring::get(&moved, "google")
                    .unwrap()
                    .unwrap()
                    .as_str(),
                "move-fixture"
            );
        };
        let removed = copy_profile("copied-profile-removed");
        let copy_engine =
            Engine::open_with_programs(&removed, std::collections::HashMap::new()).unwrap();
        let settings = copy_engine.image_settings().unwrap();
        let google = &settings["providers"][0];
        assert_eq!(google["id"], "google");
        assert_eq!(google["configured"], false);
        assert_eq!(google["requiresReentry"], true);
        assert!(copy_engine.key_for_picture("google").unwrap().is_none());
        copy_engine.set_image_provider_key("google", None).unwrap();
        copy_engine.shutdown();
        assert_original();

        let copy = copy_profile("copied-profile-saved");
        let copy_engine =
            Engine::open_with_programs(&copy, std::collections::HashMap::new()).unwrap();
        copy_engine
            .set_image_provider_key("google", Some("copy-fixture"))
            .unwrap();
        assert_eq!(
            copy_engine
                .key_for_picture("google")
                .unwrap()
                .unwrap()
                .as_str(),
            "copy-fixture"
        );
        assert_original();
        copy_engine.set_image_provider_key("google", None).unwrap();
        assert!(copy_engine.key_for_picture("google").unwrap().is_none());
        copy_engine.shutdown();
        assert_original();
        image_keyring::set(&moved, "google", None).unwrap();
        fs::rename(&moved, &state).unwrap();

        // The driver locks the collection after this subprocess exits.
        if std::env::var("AMPLEFILE_TEST_RELEASED_KWALLET").as_deref() != Ok("kwallet6") {
            image_keyring::set(&state, "openai", Some("lock-fixture")).unwrap();
            fs::remove_file(image_keyring::marker(&state, "google")).unwrap();
        }
    }
}

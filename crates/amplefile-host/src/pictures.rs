use crate::{HostClient, wire::Command};
use serde_json::Value;
use std::io;
use uuid::Uuid;

impl HostClient {
    pub fn image_settings(&self) -> io::Result<Value> {
        self.call(Command::ImageSettings)
    }
    pub fn set_image_model(
        &self,
        model: Option<amplefile_engine::ImageModelChoice>,
    ) -> io::Result<()> {
        self.call(Command::SetImageModel { model })
    }
    pub fn set_image_provider_key(&self, provider: String, key: Option<String>) -> io::Result<()> {
        self.call(Command::SetImageProviderKey { provider, key })
    }

    pub fn change_image_provider_key(
        &self,
        provider: String,
        key: Option<String>,
        revision: String,
    ) -> io::Result<bool> {
        self.call(Command::ChangeImageProviderKey {
            provider,
            key,
            revision,
        })
    }

    pub fn add_generated_image(&self, folder: &str, picture: &str) -> io::Result<Value> {
        self.call(Command::AddGeneratedImage {
            id: Uuid::new_v4(),
            folder: folder.to_owned(),
            picture: picture.to_owned(),
        })
    }

    pub fn generated_image_placement(
        &self,
        folder: &str,
        picture: &str,
    ) -> io::Result<Option<String>> {
        self.call(Command::GeneratedImagePlacement {
            folder: folder.to_owned(),
            picture: picture.to_owned(),
        })
    }
}

use crate::{HostClient, wire::Command};
use serde_json::Value;
use uuid::Uuid;

impl HostClient {
    pub fn image_settings(&self) -> crate::HostResult<Value> {
        self.call(Command::ImageSettings)
    }
    pub fn set_image_model(
        &self,
        model: Option<amplefile_engine::ImageModelChoice>,
    ) -> std::io::Result<()> {
        self.call(Command::SetImageModel { model })
            .map_err(std::io::Error::from)
    }
    pub fn set_image_provider_key(
        &self,
        provider: String,
        key: Option<String>,
    ) -> crate::HostResult<()> {
        self.call(Command::SetImageProviderKey { provider, key })
    }

    pub fn change_image_provider_key(
        &self,
        provider: String,
        key: Option<String>,
        revision: String,
    ) -> crate::HostResult<bool> {
        self.call(Command::ChangeImageProviderKey {
            provider,
            key,
            revision,
        })
    }

    pub fn add_generated_image(&self, folder: &str, picture: &str) -> crate::HostResult<Value> {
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
    ) -> std::io::Result<Option<String>> {
        self.call(Command::GeneratedImagePlacement {
            folder: folder.to_owned(),
            picture: picture.to_owned(),
        })
        .map_err(std::io::Error::from)
    }
}

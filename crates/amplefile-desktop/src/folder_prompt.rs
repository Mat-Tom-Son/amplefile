use crate::desktop_preferences;
use gpui::{App, PathPromptOptions, Task, Window};
use std::{
    io,
    path::{Path, PathBuf},
};

pub(super) fn choose(
    state: &Path,
    title: &'static str,
    label: &'static str,
    window: &Window,
    cx: &mut App,
) -> Task<io::Result<Option<PathBuf>>> {
    let state = state.to_owned();
    #[cfg(target_os = "linux")]
    if amplefile_core::identity::RELEASED_LINUX {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let parent = match HasWindowHandle::window_handle(window)
            .ok()
            .map(|handle| handle.as_raw())
        {
            Some(RawWindowHandle::Xcb(handle)) => format!("x11:{:x}", handle.window),
            Some(RawWindowHandle::Xlib(handle)) => format!("x11:{:x}", handle.window),
            _ => String::new(),
        };
        return cx.background_executor().spawn(async move {
            let initial = desktop_preferences::picker_directory(&state)
                .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
                .unwrap_or_else(|| PathBuf::from("/"));
            let choice =
                amplefile_platform::portal_file::choose_folder(title, label, &parent, &initial)?;
            remember(&state, choice)
        });
    }
    let _ = (title, window);
    let picked = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some(label.into()),
    });
    cx.spawn(async move |_| {
        let paths = picked
            .await
            .map_err(io::Error::other)?
            .map_err(io::Error::other)?;
        remember(&state, paths.and_then(|paths| paths.into_iter().next()))
    })
}

fn remember(state: &Path, picked: Option<PathBuf>) -> io::Result<Option<PathBuf>> {
    if let Some(path) = &picked
        && let Err(error) = desktop_preferences::save_picker_directory(state, path)
    {
        eprintln!("Could not remember the folder picker directory: {error}");
    }
    Ok(picked)
}

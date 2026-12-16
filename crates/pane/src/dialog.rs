//! Native file requests are values. The shell supplies its own parent
//! handle and returns only the paths the user chose.
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Open,
    Multiple,
    Folder,
    Save,
    Error,
}
#[derive(Default, Debug, Serialize, Deserialize)]
pub struct Request {
    pub kind: Kind,
    pub filters: Vec<(String, Vec<String>)>,
    pub directory: Option<PathBuf>,
    pub file_name: Option<String>,
    pub title: Option<String>,
}

#[cfg(feature = "guest")]
pub use proxy::*;

#[cfg(feature = "guest")]
mod proxy {
    use super::*;
    use crate::{guest::enabled, read, send};
    use std::{
        io::BufReader,
        net::{Ipv4Addr, TcpStream},
        path::Path,
        time::Duration,
    };

    fn pick(request: Request) -> anyhow::Result<Vec<PathBuf>> {
        let port = std::env::var("CUTROOM_FILES")?.parse::<u16>()?;
        let nonce = std::env::var("CUTROOM_EMBED_NONCE")?;
        let mut channel = TcpStream::connect_timeout(
            &(Ipv4Addr::LOCALHOST, port).into(),
            Duration::from_secs(3),
        )?;
        channel.set_write_timeout(Some(Duration::from_secs(3)))?;
        send(&mut channel, &(nonce, request))?;
        read(&mut BufReader::new(channel))
    }

    #[derive(Default)]
    pub struct FileDialog(Request);
    impl FileDialog {
        pub fn new() -> Self {
            Self::default()
        }
        pub fn add_filter(mut self, name: impl Into<String>, extensions: &[impl ToString]) -> Self {
            self.0.filters.push((
                name.into(),
                extensions.iter().map(ToString::to_string).collect(),
            ));
            self
        }
        pub fn set_directory(mut self, dir: impl AsRef<Path>) -> Self {
            self.0.directory = Some(dir.as_ref().to_path_buf());
            self
        }
        pub fn set_file_name(mut self, name: impl Into<String>) -> Self {
            self.0.file_name = Some(name.into());
            self
        }
        pub fn set_title(mut self, title: impl Into<String>) -> Self {
            self.0.title = Some(title.into());
            self
        }
        fn choose(mut self, kind: Kind) -> Option<Vec<PathBuf>> {
            if enabled() {
                self.0.kind = kind;
                return pick(self.0).ok().filter(|paths| !paths.is_empty());
            }
            let mut dialog = rfd::FileDialog::new();
            for (label, types) in self.0.filters {
                dialog = dialog.add_filter(label, &types);
            }
            if let Some(dir) = self.0.directory {
                dialog = dialog.set_directory(dir);
            }
            if let Some(name) = self.0.file_name {
                dialog = dialog.set_file_name(name);
            }
            if let Some(title) = self.0.title {
                dialog = dialog.set_title(title);
            }
            match kind {
                Kind::Open => dialog.pick_file(),
                Kind::Multiple => return dialog.pick_files(),
                Kind::Folder => dialog.pick_folder(),
                Kind::Save => dialog.save_file(),
                Kind::Error => None,
            }
            .map(|path| vec![path])
        }
        pub fn pick_file(self) -> Option<PathBuf> {
            self.choose(Kind::Open)?.pop()
        }
        pub fn pick_files(self) -> Option<Vec<PathBuf>> {
            self.choose(Kind::Multiple)
        }
        pub fn save_file(self) -> Option<PathBuf> {
            self.choose(Kind::Save)?.pop()
        }
        pub fn pick_folder(self) -> Option<PathBuf> {
            self.choose(Kind::Folder)?.pop()
        }
    }

    /// Startup errors must not open a second application or expose a raw
    /// diagnostic. The host identifies the failing workspace and offers recovery.
    #[derive(Default)]
    pub struct MessageDialog(rfd::MessageDialog);
    impl MessageDialog {
        pub fn new() -> Self {
            Self(rfd::MessageDialog::new())
        }
        pub fn set_level(self, level: rfd::MessageLevel) -> Self {
            Self(self.0.set_level(level))
        }
        pub fn set_title(self, title: impl Into<String>) -> Self {
            Self(self.0.set_title(title))
        }
        pub fn set_buttons(self, buttons: rfd::MessageButtons) -> Self {
            Self(self.0.set_buttons(buttons))
        }
        pub fn set_description(self, description: impl Into<String>) -> Self {
            Self(self.0.set_description(description))
        }
        pub fn show(self) -> rfd::MessageDialogResult {
            if !enabled() {
                return self.0.show();
            }
            let _ = pick(Request {
                kind: Kind::Error,
                ..Default::default()
            });
            rfd::MessageDialogResult::Ok
        }
    }
}

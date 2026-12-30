mod folder;
mod icon;
mod quote;
mod view;
mod walk;

use super::Readings;
use crate::{
    config,
    ini::{Ini, Options},
};
use anyhow::{Result, ensure};
use std::{
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

pub(crate) enum Snapshot {
    Missing,
    Folder(folder::Totals),
    Quotes(quote::Quotes),
    View(view::Listing),
}

enum Operation {
    Folder(folder::Folder),
    Quote(quote::Quote),
    View(view::Config),
}

pub(crate) struct Scan {
    path: PathBuf,
    operation: Arc<Operation>,
}

impl Scan {
    pub fn run(&self) -> Result<Snapshot> {
        if self.path.as_os_str().is_empty()
            && let Operation::View(config) = self.operation.as_ref()
        {
            return Ok(Snapshot::View(config.scan(&self.path)?));
        }
        ensure!(
            config::local_path(&self.path),
            "expected a local file or folder"
        );
        let Ok(meta) = self.path.symlink_metadata() else {
            return Ok(Snapshot::Missing);
        };
        ensure!(
            meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "reparse points are not supported"
        );
        match self.operation.as_ref() {
            Operation::Folder(folder) => Ok(Snapshot::Folder(folder.scan(&self.path)?)),
            Operation::Quote(quote) => Ok(Snapshot::Quotes(quote.load(&self.path, &meta)?)),
            Operation::View(config) => Ok(Snapshot::View(config.scan(&self.path)?)),
        }
    }
}

enum Field {
    Folder(folder::Info),
    View(view::Selection),
    Quote,
}

pub(super) struct FileMeasure {
    path: String,
    parent: Option<String>,
    field: Field,
    operation: Option<Arc<Operation>>,
    result: Option<Arc<Snapshot>>,
    last_scan: Option<Instant>,
    pending: Option<Arc<Scan>>,
    sent: bool,
    finished: bool,
    icon: Option<icon::Export>,
}

fn reference(path: &str) -> Option<String> {
    path.strip_prefix('[')?
        .strip_suffix(']')
        .map(str::to_ascii_lowercase)
}

impl FileMeasure {
    pub fn parse(kind: &str, opts: &Options, source: &str) -> Result<Self> {
        let (key, field) = match kind {
            "quote" => ("pathname", Field::Quote),
            "folderinfo" => ("folder", Field::Folder(folder::Info::parse(opts, source))),
            "fileview" => ("path", Field::View(view::Selection::parse(opts, source)?)),
            _ => anyhow::bail!("invalid file measure {kind}"),
        };
        let path = opts.get(key).cloned().unwrap_or_default();
        let parent = if matches!(field, Field::Quote) {
            None
        } else {
            reference(&path)
        };
        let operation = if parent.is_some() {
            None
        } else {
            Some(Arc::new(match field {
                Field::Quote => Operation::Quote(quote::Quote::parse(opts)),
                Field::Folder(_) => Operation::Folder(folder::Folder::parse(opts)?),
                Field::View(_) => Operation::View(view::Config::parse(opts, source)?),
            }))
        };
        Ok(Self {
            path,
            parent,
            field,
            operation,
            result: None,
            last_scan: None,
            pending: None,
            sent: false,
            finished: false,
            icon: None,
        })
    }

    pub fn parent(&self) -> Option<&str> {
        self.parent.as_deref()
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn textual(&self) -> bool {
        match self.field {
            Field::Folder(_) => false,
            Field::Quote => true,
            Field::View(field) => field.textual(),
        }
    }

    pub fn finished(&mut self) -> bool {
        std::mem::take(&mut self.finished)
    }

    pub fn snapshot(&self) -> Option<Arc<Snapshot>> {
        self.result.clone()
    }

    pub fn update(&mut self, ini: &Ini, background: bool) -> Result<()> {
        let Some(operation) = &self.operation else {
            return Ok(());
        };
        if self.pending.is_some() {
            return Ok(());
        }
        let root = Path::new(ini.variable("currentpath").unwrap_or("."));
        let path = if self.path.is_empty() {
            if !matches!(self.field, Field::View(_)) {
                return Ok(());
            }
            PathBuf::new()
        } else {
            std::path::absolute(root.join(&self.path))?
        };
        match self.result.as_deref() {
            Some(Snapshot::View(_)) => return Ok(()),
            Some(Snapshot::Quotes(quotes)) if quotes.unchanged(&path) => return Ok(()),
            _ if matches!(operation.as_ref(), Operation::Folder(_))
                && self
                    .last_scan
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(10)) =>
            {
                return Ok(());
            }
            _ => {}
        }
        let job = Arc::new(Scan {
            path,
            operation: operation.clone(),
        });
        if background {
            self.pending = Some(job);
            self.sent = false;
        } else {
            self.install(job.run()?);
        }
        Ok(())
    }

    pub fn take_scan(&mut self) -> Option<Arc<Scan>> {
        if self.sent {
            return None;
        }
        let job = self.pending.clone()?;
        self.sent = true;
        Some(job)
    }

    pub fn complete(&mut self, job: &Arc<Scan>, result: Snapshot) -> bool {
        if !self
            .pending
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, job))
        {
            return false;
        }
        self.pending = None;
        self.install(result);
        true
    }

    fn install(&mut self, result: Snapshot) {
        self.finished = matches!(result, Snapshot::View(_));
        self.result = Some(Arc::new(result));
        self.last_scan = Some(Instant::now());
    }

    pub fn enable_icon_export(&mut self, ini: &Ini, options: &Options) -> Result<()> {
        if self.icon.is_none()
            && let Field::View(field) = &self.field
            && field.is_icon()
            && let Some(path) = options.get("iconpath").filter(|s| !s.is_empty())
        {
            self.icon = Some(icon::Export::new(ini, Path::new(path))?);
        }
        Ok(())
    }

    pub fn value(&mut self, values: &Readings) -> Result<(f64, Option<String>)> {
        let data = match &self.parent {
            Some(name) => values.get(name).and_then(|r| r.files.as_deref()),
            None => self.result.as_deref(),
        };
        let (number, mut text) = match (&self.field, data) {
            (Field::Folder(info), Some(Snapshot::Folder(totals))) => (info.read(totals), None),
            (Field::View(field), Some(Snapshot::View(listing))) => field.value(listing),
            (Field::Quote, Some(Snapshot::Quotes(quotes))) => {
                (0., Some(quotes.choose().to_owned()))
            }
            _ if self.textual() => (0., Some(String::new())),
            _ => (0., None),
        };
        if let Some(export) = &mut self.icon
            && let Some(name) = &mut text
            && let Some(spec) = crate::raster::system_image::spec(name)
        {
            *name = export.save(spec)?;
        }
        Ok((number, text))
    }
}
pub(super) enum Navigation {
    Ignore,
    Open(PathBuf),
    Properties(PathBuf),
    ContextMenu(PathBuf),
    Read(Option<PathBuf>),
    Page(view::Listing),
}

impl FileMeasure {
    pub fn navigation(
        &self,
        command: &str,
        values: &Readings,
        name: &str,
    ) -> Result<Option<Navigation>> {
        let Field::View(selection) = self.field else {
            return Ok(None);
        };
        if self.pending.is_some() {
            return Ok(Some(Navigation::Ignore));
        }
        let data = match &self.parent {
            Some(name) => values.get(name).and_then(|r| r.files.as_deref()),
            None => self.result.as_deref(),
        };
        let Some(Snapshot::View(listing)) = data else {
            if self.parent.is_some() {
                view::unknown_command(name, command);
            }
            return Ok(Some(
                if self.parent.is_none() && command.eq_ignore_ascii_case("update") {
                    Navigation::Read(None)
                } else {
                    Navigation::Ignore
                },
            ));
        };
        listing
            .command(self.parent.is_some().then_some(selection), command, name)
            .map(Some)
    }

    pub fn page(&mut self, listing: view::Listing) {
        self.result = Some(Arc::new(Snapshot::View(listing)));
    }

    pub fn rescan(&mut self, path: Option<PathBuf>, ini: &Ini, background: bool) -> Result<()> {
        if let Some(path) = path {
            self.path = path.to_string_lossy().into_owned();
        }
        self.result = None;
        self.update(ini, background)
    }
}

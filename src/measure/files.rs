mod folder;
mod quote;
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
}

enum Operation {
    Folder(folder::Folder),
    Quote(quote::Quote),
}

pub(crate) struct Scan {
    path: PathBuf,
    operation: Arc<Operation>,
}

impl Scan {
    pub fn run(&self) -> Result<Snapshot> {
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
        }
    }
}

enum Field {
    Folder(folder::Info),
    Quote,
}

pub(crate) struct FileMeasure {
    path: String,
    parent: Option<String>,
    field: Field,
    operation: Option<Arc<Operation>>,
    result: Option<Arc<Snapshot>>,
    last_scan: Option<Instant>,
    pending: Option<Arc<Scan>>,
    sent: bool,
}

fn reference(path: &str) -> Option<String> {
    path.strip_prefix('[')?
        .strip_suffix(']')
        .map(str::to_ascii_lowercase)
}

impl FileMeasure {
    pub fn parse(kind: &str, opts: &Options) -> Result<Self> {
        let (key, field) = match kind {
            "quote" => ("pathname", Field::Quote),
            "folderinfo" => ("folder", Field::Folder(folder::Info::parse(opts)?)),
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
        })
    }

    pub fn parent(&self) -> Option<&str> {
        self.parent.as_deref()
    }

    pub fn pending(&self) -> bool {
        self.pending.is_some()
    }

    pub fn textual(&self) -> bool {
        matches!(self.field, Field::Quote)
    }

    pub fn snapshot(&self) -> Option<Arc<Snapshot>> {
        self.result.clone()
    }

    pub fn update(&mut self, ini: &Ini, background: bool) -> Result<()> {
        let Some(operation) = &self.operation else {
            return Ok(());
        };
        if self.pending.is_some() || self.path.is_empty() {
            return Ok(());
        }
        let root = Path::new(ini.variable("currentpath").unwrap_or("."));
        let path = std::path::absolute(root.join(&self.path))?;
        match self.result.as_deref() {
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
        self.result = Some(Arc::new(result));
        self.last_scan = Some(Instant::now());
    }

    pub fn value(&self, values: &Readings) -> (f64, Option<String>) {
        let data = match &self.parent {
            Some(name) => values.get(name).and_then(|r| r.files.as_deref()),
            None => self.result.as_deref(),
        };
        match (&self.field, data) {
            (Field::Folder(info), Some(Snapshot::Folder(totals))) => (info.read(totals), None),
            (Field::Quote, Some(Snapshot::Quotes(quotes))) => {
                (0., Some(quotes.choose().to_owned()))
            }
            (Field::Quote, _) => (0., Some(String::new())),
            _ => (0., None),
        }
    }
}

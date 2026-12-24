#[cfg(test)]
mod json_tests;
use super::string::NumberFormat;
use crate::ini::Options;
use crate::pattern::Pattern;
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    path::{Component, Path, PathBuf},
    sync::{Arc, LazyLock},
    time::Duration,
};
use url::Url;
use windows::Win32::Globalization::{
    CP_ACP, CP_UTF8, MB_ERR_INVALID_CHARS, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar,
};

const LIMIT: u64 = 4 * 1024 * 1024;
const DEFAULT_USER_AGENT: &str = "Rainmeter WebParser plugin";
static CLIENT: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(12)))
        .build()
        .into()
});

#[derive(Clone)]
pub struct Request {
    url: Url,
    pattern: Option<Pattern>,
    pub json: bool,
    user_agent: String,
    headers: Vec<(String, String)>,
    download: Option<DownloadTarget>,
    code_page: u32,
    debug: u8,
    debug_file: Option<PathBuf>,
}

#[derive(Clone, PartialEq, Eq)]
enum DownloadTarget {
    Temp,
    File(PathBuf),
}

pub enum Response {
    Captures(Vec<String>),
    Json(serde_json::Value),
    ParseError(anyhow::Error),
    Downloaded(String),
    DownloadError(anyhow::Error),
}

impl Request {
    pub fn fetch(&self) -> Result<Response> {
        if let Some(target) = &self.download {
            return Ok(match self.download_bytes(target) {
                Ok(path) => Response::Downloaded(path),
                Err(error) => Response::DownloadError(error),
            });
        }
        let bytes = self.read_bytes()?;
        if self.debug == 2
            && let Some(path) = &self.debug_file
            && let Err(error) = fs::write(path, &bytes)
        {
            eprintln!(
                "[WebParser] Failed to dump debug data to {}: {error}",
                path.display()
            );
        }
        let text = decode_text(&bytes, self.code_page, self.url.scheme() == "file");
        Ok(self.parse(&text).unwrap_or_else(Response::ParseError))
    }

    pub fn is_download(&self) -> bool {
        self.download.is_some()
    }

    fn download_bytes(&self, target: &DownloadTarget) -> Result<String> {
        let bytes = self.read_bytes()?;
        let path = match target {
            DownloadTarget::Temp => write_temp(&self.url, &bytes)?,
            DownloadTarget::File(path) => {
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::write(path, &bytes)?;
                path.clone()
            }
        };
        Ok(path.to_string_lossy().into_owned())
    }

    fn read_bytes(&self) -> Result<Vec<u8>> {
        match self.url.scheme() {
            "file" => {
                ensure!(
                    self.url.host_str().is_none_or(|host| host == "localhost"),
                    "file URL must refer to a local path"
                );
                let path = self
                    .url
                    .to_file_path()
                    .map_err(|_| anyhow::anyhow!("invalid file URL"))?;
                let mut bytes = Vec::new();
                File::open(path)?.take(LIMIT + 1).read_to_end(&mut bytes)?;
                ensure!(bytes.len() as u64 <= LIMIT, "file too large");
                Ok(bytes)
            }
            "http" | "https" => {
                let mut request = CLIENT
                    .get(self.url.as_str())
                    .header("User-Agent", self.user_agent.as_str());
                for (name, value) in &self.headers {
                    request = request.header(name.as_str(), value.as_str());
                }
                Ok(request
                    .call()?
                    .body_mut()
                    .with_config()
                    .limit(LIMIT)
                    .read_to_vec()?)
            }
            _ => bail!("unsupported URL scheme"),
        }
    }

    fn parse(&self, text: &str) -> Result<Response> {
        if self.json {
            let text = text.strip_prefix('\u{feff}').unwrap_or(text);
            Ok(Response::Json(serde_json::from_str(text)?))
        } else {
            Ok(Response::Captures(captures_with_debug(
                self.pattern.as_ref(),
                text,
                self.debug,
            )?))
        }
    }
}

#[cfg(test)]
fn captures(pattern: Option<&Pattern>, input: &str) -> Result<Vec<String>> {
    captures_with_debug(pattern, input, 0)
}

fn captures_with_debug(pattern: Option<&Pattern>, input: &str, debug: u8) -> Result<Vec<String>> {
    let Some(pattern) = pattern else {
        return Ok(vec![input.to_string()]);
    };
    let mut output = Vec::new();
    pattern.for_matches(input, |_, groups| {
        let mut bytes = 0;
        for index in 0..groups.len().min(100) {
            let text = groups.get(index)?.unwrap_or_default();
            bytes += text.len();
            ensure!(bytes <= LIMIT as usize * 3, "captured text too large");
            if debug == 1 {
                let preview: String = text.chars().take(256).collect();
                eprintln!("WebParser: Index {index:2}: {preview}");
            }
            output.push(text.to_owned());
        }
        Ok(false)
    })?;
    ensure!(!output.is_empty(), "RegExp did not match");
    Ok(output)
}

fn decode_text(bytes: &[u8], code_page: u32, local_file: bool) -> String {
    if local_file && matches!(code_page, 0 | 65001) {
        if bytes.starts_with(&[0xef, 0xbb, 0xbf]) {
            return decode_multibyte(&bytes[3..], CP_UTF8, true).unwrap_or_default();
        }
        if bytes.starts_with(&[0xff, 0xfe]) {
            if !bytes.len().is_multiple_of(2) {
                return String::new();
            }
            return decode_utf16le(&bytes[2..]);
        }
        return decode_multibyte(bytes, CP_UTF8, true)
            .or_else(|_| decode_multibyte(bytes, CP_ACP, false))
            .unwrap_or_default();
    }
    if code_page == 1200 {
        let bytes = bytes.strip_prefix(&[0xff, 0xfe]).unwrap_or(bytes);
        return decode_utf16le(bytes);
    }
    let code_page = if code_page == 0 { CP_UTF8 } else { code_page };
    decode_multibyte(bytes, code_page, false).unwrap_or_default()
}

fn decode_multibyte(bytes: &[u8], code_page: u32, strict: bool) -> Result<String> {
    if bytes.is_empty() {
        return Ok(String::new());
    }
    let flags = if strict {
        MB_ERR_INVALID_CHARS
    } else {
        MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0)
    };
    // SAFETY: bytes remains live for the call and null output queries the required length.
    let len = unsafe { MultiByteToWideChar(code_page, flags, bytes, None) };
    if len <= 0 {
        bail!("invalid text for code page {code_page}");
    }
    let mut wide = vec![0_u16; len as usize];
    // SAFETY: wide has capacity len and bytes remains live for the call.
    let written = unsafe { MultiByteToWideChar(code_page, flags, bytes, Some(&mut wide)) };
    if written <= 0 {
        bail!("invalid text for code page {code_page}");
    }
    wide.truncate(written as usize);
    Ok(String::from_utf16(&wide)?)
}

fn decode_utf16le(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| u16::from_le_bytes(*pair))
        .collect();
    String::from_utf16_lossy(&units)
}

fn temp_file_name(url: &Url) -> String {
    let raw = url.as_str();
    let end = raw.find(['?', '#']).unwrap_or(raw.len());
    let path = &raw[..end];
    let start = path.rfind('/').map_or(0, |index| index + 1);
    let mut name = path[start..].to_owned();
    for character in ['\\', '/', ':', '*', '?', '"', '<', '>', '|'] {
        name = name.replace(character, "_");
    }
    name = name
        .chars()
        .map(|character| {
            if character.is_control() {
                '_'
            } else {
                character
            }
        })
        .collect();
    let name = name.trim_end_matches([' ', '.']);
    if name.is_empty() || name == "." || name == ".." {
        "index".to_owned()
    } else {
        name.to_owned()
    }
}

fn write_temp(url: &Url, bytes: &[u8]) -> Result<PathBuf> {
    let directory = std::env::temp_dir().join("Rainmeter-Cache");
    fs::create_dir_all(&directory)?;
    let name = temp_file_name(url);
    let (stem, extension) = match name.rfind('.') {
        Some(index) => (&name[..index], &name[index..]),
        None => (name.as_str(), ""),
    };
    let mut serial = 0_u32;
    loop {
        let candidate = if serial == 0 {
            name.clone()
        } else {
            format!("{stem}_{serial}{extension}")
        };
        let path = directory.join(candidate);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => {
                if let Err(error) = file.write_all(bytes) {
                    drop(file);
                    let _ = fs::remove_file(&path);
                    return Err(error.into());
                }
                return Ok(path);
            }
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {
                serial = serial
                    .checked_add(1)
                    .context("too many cached WebParser downloads")?;
            }
            Err(error) => return Err(error.into()),
        }
    }
}

enum Input {
    Parent {
        name: String,
        pattern: Option<Pattern>,
    },
    Fetch(Arc<Request>),
}

struct DownloadedFile {
    path: PathBuf,
    temporary: bool,
}

pub struct Web {
    input: Input,
    pointer: Option<String>,
    index: usize,
    second: usize,
    decode_references: u8,
    decode_code_points: bool,
    download: bool,
    download_file: Option<PathBuf>,
    pending_download: Option<Arc<Request>>,
    active_download: Option<Arc<Request>>,
    downloaded_file: Option<DownloadedFile>,
    download_error: bool,
    debug: u8,
    number_format: NumberFormat,
    pub value: String,
    error: String,
    remaining: u32,
    interval: u32,
    ready: bool,
}

impl Web {
    pub fn parse(opts: &Options) -> Result<Self> {
        let source = opts.get("url").context("WebParser requires URL")?;
        let pattern = opts
            .get("regexp")
            .filter(|p| !p.is_empty())
            .map(|s| Pattern::new(s))
            .transpose()?;
        let pointer = opts
            .get("jsonpointer")
            .filter(|p| !p.is_empty() && pattern.is_none())
            .cloned();
        let decode_references = match opts
            .get("decodecharacterreference")
            .map(|value| value.trim())
        {
            Some("1") => 1,
            Some("2") => 2,
            Some("3") => 3,
            _ => 0,
        };
        let decode_code_points = opts
            .get("decodecodepoints")
            .is_some_and(|value| value.trim() == "1");
        let code_page = opts
            .get("codepage")
            .map(|value| value.trim().parse::<u32>().context("invalid CodePage"))
            .transpose()?
            .unwrap_or(0);
        let debug = opts
            .get("debug")
            .map(|value| value.trim().parse::<u8>().context("invalid Debug"))
            .transpose()?
            .unwrap_or(0);
        let debug_file = (debug == 2).then(|| {
            let path = opts
                .get("debug2file")
                .map(|value| value.trim())
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("WebParserDump.txt"));
            if path.is_absolute() {
                path
            } else if let Some(skin) = opts.get("$skinpath") {
                Path::new(skin).join(path)
            } else {
                path
            }
        });
        let number_format = NumberFormat::parse(opts)?;
        let download = opts
            .get("download")
            .is_some_and(|value| value.trim() == "1");
        let mut download_file = download
            .then(|| {
                opts.get("downloadfile")
                    .map(|value| value.trim())
                    .filter(|value| !value.is_empty())
                    .map(PathBuf::from)
            })
            .flatten();
        if let (Some(folder), Some(file)) = (
            opts.get("$downloadfolder").map(PathBuf::from),
            download_file.as_mut(),
        ) {
            *file = confined_download_path(&folder, file.as_path())?;
        }
        let direct_download = download && pattern.is_none() && pointer.is_none();
        let target = download_file.as_ref().map_or(DownloadTarget::Temp, |path| {
            DownloadTarget::File(path.clone())
        });
        let input = if let Some(name) = source.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
            Input::Parent {
                name: name.to_ascii_lowercase(),
                pattern,
            }
        } else {
            let url = Url::parse(source)?;
            ensure!(
                matches!(url.scheme(), "file" | "http" | "https"),
                "unsupported WebParser protocol"
            );
            let user_agent = opts
                .get("useragent")
                .map(String::as_str)
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .unwrap_or(DEFAULT_USER_AGENT)
                .to_owned();
            let mut headers = Vec::new();
            for index in 1.. {
                let key = if index == 1 {
                    "header".to_owned()
                } else {
                    format!("header{index}")
                };
                let Some(raw) = opts.get(&key).filter(|value| !value.trim().is_empty()) else {
                    break;
                };
                if let Some((name, value)) = raw.split_once(':') {
                    let name = name.trim();
                    if !name.is_empty() {
                        headers.push((name.to_owned(), value.trim().to_owned()));
                    }
                }
            }
            let force_reload = opts
                .get("forcereload")
                .is_some_and(|value| value.trim() == "1")
                || opts.get("flags").is_some_and(|flags| {
                    flags
                        .split('|')
                        .any(|flag| flag.trim().eq_ignore_ascii_case("ForceReload"))
                });
            if force_reload {
                if !has_header(&headers, "cache-control") {
                    headers.push(("Cache-Control".into(), "no-cache".into()));
                }
                if !has_header(&headers, "pragma") {
                    headers.push(("Pragma".into(), "no-cache".into()));
                }
            }
            Input::Fetch(Arc::new(Request {
                url,
                pattern,
                json: pointer.is_some(),
                user_agent,
                headers,
                download: direct_download.then(|| target.clone()),
                code_page,
                debug,
                debug_file,
            }))
        };
        let index = |key| {
            opts.get(key)
                .filter(|_| pointer.is_none())
                .map_or(Ok(0), |s| s.parse::<usize>())
        };
        let second = index("stringindex2")?;
        let index = index("stringindex")?;
        ensure!(
            index < 100 && second < 100,
            "StringIndex must be between 0 and 99"
        );
        let interval = opts
            .get("updaterate")
            .map_or(Ok(600), |s| s.parse::<u32>())?
            .max(1);
        Ok(Self {
            input,
            pointer,
            index,
            second,
            decode_references,
            decode_code_points,
            download,
            download_file,
            pending_download: None,
            active_download: None,
            downloaded_file: None,
            download_error: false,
            debug,
            number_format,
            value: String::new(),
            error: opts.get("errorstring").cloned().unwrap_or_default(),
            remaining: 0,
            interval,
            ready: false,
        })
    }

    pub fn tick(&mut self) {
        if self.remaining == 0 {
            self.ready = true;
            self.remaining = self.interval;
        }
        self.remaining -= 1;
    }

    pub fn inherit(&mut self, previous: &mut Self) {
        self.value = std::mem::take(&mut previous.value);
        self.remaining = previous.remaining.min(self.interval);
        let same_download =
            self.download == previous.download && self.download_file == previous.download_file;
        if same_download {
            self.downloaded_file = previous.downloaded_file.take();
        } else if previous
            .downloaded_file
            .as_ref()
            .is_some_and(|file| file.temporary)
        {
            self.value.clear();
        }
        let same_fetch = if let (Input::Fetch(next), Input::Fetch(old)) =
            (&mut self.input, &previous.input)
            && next.url == old.url
            && next.json == old.json
            && next.user_agent == old.user_agent
            && next.headers == old.headers
            && next.download == old.download
            && next.code_page == old.code_page
            && next.debug == old.debug
            && next.debug_file == old.debug_file
            && next.pattern.as_ref().map(Pattern::as_str)
                == old.pattern.as_ref().map(Pattern::as_str)
        {
            *next = old.clone();
            true
        } else {
            false
        };
        let same_parent = matches!(
            (&self.input, &previous.input),
            (
                Input::Parent {
                    name: next_name,
                    pattern: next_pattern
                },
                Input::Parent {
                    name: old_name,
                    pattern: old_pattern
                }
            ) if next_name == old_name
                && next_pattern.as_ref().map(Pattern::as_str)
                    == old_pattern.as_ref().map(Pattern::as_str)
        );
        if same_download && (same_fetch || same_parent) {
            self.pending_download = previous.pending_download.take();
            self.active_download = previous.active_download.take();
        }
    }

    pub fn refetch(&mut self) -> Result<()> {
        if let Input::Fetch(request) = &mut self.input {
            *request = Arc::new(request.as_ref().clone());
        }
        self.pending_download = None;
        self.active_download = None;
        self.download_error = false;
        self.remaining = 0;
        self.ready = false;
        Ok(())
    }

    pub fn reset(&mut self) {
        self.value.clear();
        self.pending_download = None;
        self.active_download = None;
        self.download_error = false;
        self.remove_downloaded_file();
    }

    pub fn take_request(&mut self, allow_web: bool) -> Option<Arc<Request>> {
        if let Some(request) = self.pending_download.take() {
            if !allow_web && request.url.scheme() != "file" {
                return None;
            }
            self.active_download = Some(request.clone());
            return Some(request);
        }
        if self.active_download.is_some() {
            return None;
        }
        let Input::Fetch(request) = &self.input else {
            return None;
        };
        if !self.ready {
            return None;
        }
        self.ready = false;
        if !allow_web && request.url.scheme() != "file" {
            return None;
        }
        Some(request.clone())
    }

    pub fn owns(&self, request: &Arc<Request>) -> bool {
        matches!(&self.input, Input::Fetch(current) if Arc::ptr_eq(request, current))
            || self
                .active_download
                .as_ref()
                .is_some_and(|active| Arc::ptr_eq(request, active))
    }

    pub fn download_enabled(&self) -> bool {
        self.download
    }

    pub fn number(&self) -> f64 {
        self.number_format.convert(&self.value)
    }

    pub fn take_download_error(&mut self) -> bool {
        std::mem::take(&mut self.download_error)
    }

    pub fn parent(&self) -> Option<&str> {
        match &self.input {
            Input::Parent { name, .. } => Some(name),
            Input::Fetch(_) => None,
        }
    }

    #[cfg(test)]
    pub fn apply_json<'a>(
        &mut self,
        data: Option<&'a serde_json::Value>,
    ) -> Option<&'a serde_json::Value> {
        self.apply_json_capture(data, None)
    }

    pub fn apply_json_capture<'a>(
        &mut self,
        data: Option<&'a serde_json::Value>,
        template: Option<&Request>,
    ) -> Option<&'a serde_json::Value> {
        let selected = match self.pointer.as_deref() {
            Some("1") => data,
            Some(pointer) => data.and_then(|value| value.pointer(pointer)),
            None => None,
        };
        let value = match selected {
            None => None,
            Some(_) if self.pointer.as_deref() == Some("1") => Some(String::new()),
            Some(serde_json::Value::String(text)) => Some(self.decode_value(text)),
            Some(value) => Some(self.decode_value(&value.to_string())),
        };
        if self.download {
            if let Some(value) = value.filter(|value| !value.is_empty()) {
                self.queue_download(&value, template);
            }
        } else {
            self.value = value.unwrap_or_else(|| self.error.clone());
        }
        selected
    }

    #[cfg(test)]
    pub fn apply(&mut self, data: Option<&[String]>) -> bool {
        self.apply_capture(data, None)
    }

    pub fn apply_capture(&mut self, data: Option<&[String]>, template: Option<&Request>) -> bool {
        let value = match &self.input {
            Input::Parent { pattern, .. } => {
                let value = data.and_then(|d| d.get(self.index));
                if let (Some(pattern), Some(value)) = (pattern, value) {
                    captures_with_debug(Some(pattern), value, self.debug)
                        .ok()
                        .and_then(|c| c.get(self.second).cloned())
                } else {
                    value.cloned()
                }
            }
            Input::Fetch(_) => data.and_then(|d| d.get(self.index)).cloned(),
        };
        let success = value.is_some();
        match value {
            Some(value) => {
                let value = self.decode_value(&value);
                if self.download {
                    self.queue_download(&value, template);
                } else {
                    self.value = value;
                }
            }
            None if !self.download => self.value = self.error.clone(),
            None => {}
        }
        success
    }

    pub fn finish_download(&mut self, job: &Arc<Request>, path: String) {
        let temporary = self.download_file.is_none();
        let next = PathBuf::from(&path);
        if let Some(previous) = self.downloaded_file.replace(DownloadedFile {
            path: next.clone(),
            temporary,
        }) && previous.temporary
            && previous.path != next
        {
            let _ = fs::remove_file(previous.path);
        }
        self.value = path;
        self.download_error = false;
        if self
            .active_download
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, job))
        {
            self.active_download = None;
        }
    }

    pub fn fail_download(&mut self, job: &Arc<Request>) {
        if self
            .active_download
            .as_ref()
            .is_some_and(|active| Arc::ptr_eq(active, job))
        {
            self.active_download = None;
        }
        self.clear_temporary_download();
    }

    fn queue_download(&mut self, raw: &str, template: Option<&Request>) {
        let result = match template {
            Some(template) => self.download_request(raw, template),
            None => self.download_request_default(raw),
        };
        match result {
            Ok(request) => {
                self.download_error = false;
                self.active_download = None;
                self.pending_download = Some(Arc::new(request));
            }
            Err(error) => {
                eprintln!("WebParser download: {error:#}");
                self.download_error = true;
                self.active_download = None;
                self.pending_download = None;
                self.clear_temporary_download();
            }
        }
    }

    fn download_request(&self, raw: &str, template: &Request) -> Result<Request> {
        let url = resolve_download_url(&template.url, raw)?;
        Ok(Request {
            url,
            pattern: None,
            json: false,
            user_agent: template.user_agent.clone(),
            headers: template.headers.clone(),
            download: Some(self.download_target()),
            code_page: template.code_page,
            debug: 0,
            debug_file: None,
        })
    }

    fn download_request_default(&self, raw: &str) -> Result<Request> {
        let raw = raw.trim();
        ensure!(!raw.is_empty(), "download URL is empty");
        let url = Url::parse(raw)?;
        ensure!(
            matches!(url.scheme(), "file" | "http" | "https"),
            "unsupported download protocol"
        );
        Ok(Request {
            url,
            pattern: None,
            json: false,
            user_agent: DEFAULT_USER_AGENT.into(),
            headers: Vec::new(),
            download: Some(self.download_target()),
            code_page: 0,
            debug: 0,
            debug_file: None,
        })
    }

    fn download_target(&self) -> DownloadTarget {
        self.download_file
            .as_ref()
            .map_or(DownloadTarget::Temp, |path| {
                DownloadTarget::File(path.clone())
            })
    }

    fn clear_temporary_download(&mut self) {
        if self.download_file.is_none() {
            self.value.clear();
            self.remove_downloaded_file();
        }
    }

    fn remove_downloaded_file(&mut self) {
        if let Some(previous) = self.downloaded_file.take()
            && previous.temporary
        {
            let _ = fs::remove_file(previous.path);
        }
    }

    fn decode_value(&self, value: &str) -> String {
        let value = if self.decode_references == 0 {
            value.to_owned()
        } else {
            decode_character_references(value, self.decode_references)
        };
        if self.decode_code_points {
            decode_code_points(&value)
        } else {
            value
        }
    }
}

impl Drop for Web {
    fn drop(&mut self) {
        self.remove_downloaded_file();
    }
}

fn normalize_path(path: &Path) -> PathBuf {
    let mut output = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                output.pop();
            }
            Component::CurDir => {}
            component => output.push(component.as_os_str()),
        }
    }
    output
}

fn confined_download_path(folder: &Path, target: &Path) -> Result<PathBuf> {
    let folder = normalize_path(folder);
    let target = if target.is_absolute() {
        target.to_owned()
    } else {
        folder.join(target)
    };
    let target = normalize_path(&target);
    ensure!(
        target.starts_with(&folder) && target != folder,
        "DownloadFile must stay within the skin folder"
    );
    Ok(target)
}

fn resolve_download_url(base: &Url, raw: &str) -> Result<Url> {
    let raw = raw.trim();
    ensure!(!raw.is_empty(), "download URL is empty");
    let url = match Url::parse(raw) {
        Ok(url) => url,
        Err(url::ParseError::RelativeUrlWithoutBase) => base.join(raw)?,
        Err(error) => return Err(error.into()),
    };
    ensure!(
        matches!(url.scheme(), "file" | "http" | "https"),
        "unsupported download protocol"
    );
    Ok(url)
}

fn has_header(headers: &[(String, String)], name: &str) -> bool {
    headers
        .iter()
        .any(|(candidate, _)| candidate.eq_ignore_ascii_case(name))
}

fn decode_character_references(input: &str, mode: u8) -> String {
    let mut output = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('&') {
        output.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        if let Some(end) = after.bytes().take(65).position(|byte| byte == b';') {
            let token_end = start + end + 2;
            let token = &rest[start..token_end];
            if let Some(decoded) = decode_entity(token, mode) {
                output.push_str(&decoded);
                rest = &rest[token_end..];
                continue;
            }
        }
        output.push('&');
        rest = after;
    }
    output.push_str(rest);
    output
}

fn decode_entity(token: &str, mode: u8) -> Option<String> {
    let body = token.strip_prefix('&')?.strip_suffix(';')?;
    if body.is_empty() || body.len() > 64 {
        return None;
    }
    if let Some(number) = body.strip_prefix('#') {
        if mode != 1 && mode != 2 {
            return None;
        }
        let value = if let Some(hex) = number
            .strip_prefix('x')
            .or_else(|| number.strip_prefix('X'))
        {
            if hex.is_empty() || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
                return None;
            }
            u32::from_str_radix(hex, 16).ok()?
        } else {
            if number.is_empty() || !number.bytes().all(|byte| byte.is_ascii_digit()) {
                return None;
            }
            number.parse::<u32>().ok()?
        };
        let character = char::from_u32(value)?;
        if character == '\0' || (character < '\u{20}' && !character.is_ascii_whitespace()) {
            return None;
        }
        Some(character.to_string())
    } else {
        if mode != 1 && mode != 3 {
            return None;
        }
        if !body.bytes().all(|byte| byte.is_ascii_alphanumeric()) {
            return None;
        }
        let decoded = html_escape::decode_html_entities(token);
        (decoded.as_ref() != token).then(|| decoded.into_owned())
    }
}

fn decode_code_points(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut output = String::with_capacity(input.len());
    let mut index = 0;
    while index < input.len() {
        if bytes[index] == b'\\' {
            let digits = match bytes.get(index + 1) {
                Some(b'u') => 4,
                Some(b'U') => 8,
                _ => 0,
            };
            if digits > 0
                && let Some(raw) = input.get(index + 2..index + 2 + digits)
                && raw.bytes().all(|byte| byte.is_ascii_hexdigit())
                && let Ok(code) = u32::from_str_radix(raw, 16)
                && code <= 0xFFFF
                && let Some(character) = char::from_u32(code)
            {
                output.push(character);
                index += 2 + digits;
                continue;
            }
        }
        let character = input[index..].chars().next().expect("UTF-8 boundary");
        output.push(character);
        index += character.len_utf8();
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        thread,
    };

    fn serve_once(
        body: Vec<u8>,
        status: &'static str,
    ) -> Result<(std::net::SocketAddr, thread::JoinHandle<()>)> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let address = listener.local_addr()?;
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0u8; 4096];
            let _ = stream.read(&mut buffer);
            write!(
                stream,
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            )
            .unwrap();
            stream.write_all(&body).unwrap();
        });
        Ok((address, server))
    }

    #[test]
    fn network_access_is_opt_in_and_rate_limits_requests() -> Result<()> {
        let mut web = Web::parse(&Options::from([
            ("url".into(), "https://example.invalid/".into()),
            ("updaterate".into(), "2".into()),
        ]))?;
        let Input::Fetch(request) = &web.input else {
            panic!("expected fetch request");
        };
        assert_eq!(request.user_agent, DEFAULT_USER_AGENT);
        web.tick();
        assert!(web.take_request(false).is_none());
        web.tick();
        assert!(web.take_request(true).is_none());
        web.tick();
        assert!(web.take_request(true).is_some());
        assert!(web.take_request(true).is_none());
        Ok(())
    }

    #[test]
    fn web_captures_accept_lookaround_backreferences_and_unmatched_groups() -> Result<()> {
        let pattern = Pattern::new(r"(?siU)(?<=<p>)(\w+)\s+\1(?:\s+(\d+))?(?=</p>)")?;
        assert_eq!(
            captures(Some(&pattern), "<p>Hello hello</p>")?,
            ["Hello hello", "Hello", ""],
        );
        let pattern = Pattern::new(r"(?<=\btemp=)(\d+)(?=\s*C)")?;
        assert_eq!(captures(Some(&pattern), "temp=24 C")?, ["24", "24"]);
        Ok(())
    }

    #[test]
    fn child_can_extract_nested_capture() -> Result<()> {
        let parent = captures(Some(&Pattern::new("name=(.*)")?), "name=temp:42")?;
        let mut child = Web::parse(&Options::from([
            ("url".into(), "[Weather]".into()),
            ("stringindex".into(), "1".into()),
            ("regexp".into(), r"temp:(\d+)".into()),
            ("stringindex2".into(), "1".into()),
        ]))?;
        assert_eq!(child.parent(), Some("weather"));
        assert!(child.apply(Some(&parent)));
        assert_eq!(child.value, "42");
        Ok(())
    }

    #[test]
    fn sends_user_agent_custom_headers_and_force_reload_headers() -> Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", 0))?;
        let address = listener.local_addr()?;
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0u8; 4096];
            let length = stream.read(&mut buffer).unwrap();
            let request = String::from_utf8_lossy(&buffer[..length]).into_owned();
            let body = "<title>Header OK</title>";
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            )
            .unwrap();
            request
        });
        let mut web = Web::parse(&Options::from([
            ("url".into(), format!("http://{address}/test")),
            ("useragent".into(), "Stellarmeter-Test/1.0".into()),
            ("header".into(), "X-Test: alpha".into()),
            ("header2".into(), "Accept: text/plain".into()),
            ("flags".into(), "ForceReload | NoCookies".into()),
            ("regexp".into(), r"<title>(.*)</title>".into()),
        ]))?;
        web.tick();
        let request = web.take_request(true).context("request")?;
        let response = request.fetch()?;
        let received = server.join().unwrap();
        let Response::Captures(captures) = response else {
            panic!("expected captures");
        };
        assert_eq!(captures, ["<title>Header OK</title>", "Header OK"]);
        let received = received.to_ascii_lowercase();
        assert!(received.starts_with("get /test http/1.1"));
        assert!(received.contains("user-agent: stellarmeter-test/1.0"));
        assert!(received.contains("x-test: alpha"));
        assert!(received.contains("accept: text/plain"));
        assert!(received.contains("cache-control: no-cache"));
        assert!(received.contains("pragma: no-cache"));

        let legacy = Web::parse(&Options::from([
            ("url".into(), "https://example.invalid/".into()),
            ("forcereload".into(), "1".into()),
        ]))?;
        let Input::Fetch(request) = &legacy.input else {
            panic!("expected fetch request");
        };
        assert!(has_header(&request.headers, "cache-control"));
        assert!(has_header(&request.headers, "pragma"));
        Ok(())
    }

    #[test]
    fn decodes_character_reference_modes_and_code_points() -> Result<()> {
        let input = r#"&lt;A&gt; &amp; &#65; &#x42; &quot; &hellip; \u0043 \U00000044 \U0001F600"#;
        for (mode, expected) in [
            (
                "0",
                r#"&lt;A&gt; &amp; &#65; &#x42; &quot; &hellip; C D \U0001F600"#,
            ),
            ("1", "<A> & A B \" … C D \\U0001F600"),
            ("2", "&lt;A&gt; &amp; A B &quot; &hellip; C D \\U0001F600"),
            ("3", "<A> & &#65; &#x42; \" … C D \\U0001F600"),
        ] {
            let mut web = Web::parse(&Options::from([
                ("url".into(), "[Parent]".into()),
                ("decodecharacterreference".into(), mode.into()),
                ("decodecodepoints".into(), "1".into()),
            ]))?;
            assert!(web.apply(Some(&[input.to_owned()])));
            assert_eq!(web.value, expected, "mode {mode}");
        }
        Ok(())
    }

    #[test]
    fn malformed_character_references_and_code_points_remain_unchanged() -> Result<()> {
        let mut web = Web::parse(&Options::from([
            ("url".into(), "[Parent]".into()),
            ("decodecharacterreference".into(), "1".into()),
            ("decodecodepoints".into(), "1".into()),
        ]))?;
        assert!(web.apply(Some(&[
            r#"&bogus; &#xZZ; &#x110000; \uD800 \u000é \u0041"#.into()
        ])));
        assert_eq!(web.value, r#"&bogus; &#xZZ; &#x110000; \uD800 \u000é A"#);
        Ok(())
    }

    #[test]
    fn downloads_http_bytes_to_downloadfile_and_returns_path() -> Result<()> {
        let bytes = vec![0, 1, 2, 127, 128, 255];
        let (address, server) = serve_once(bytes.clone(), "200 OK")?;
        let directory = tempfile::tempdir()?;
        let target = directory.path().join("nested").join("image.bin");
        let mut web = Web::parse(&Options::from([
            ("url".into(), format!("http://{address}/image.bin")),
            ("download".into(), "1".into()),
            ("downloadfile".into(), target.to_string_lossy().into_owned()),
        ]))?;
        web.tick();
        let request = web.take_request(true).context("request")?;
        assert!(request.is_download());
        let response = request.fetch()?;
        server.join().unwrap();
        let Response::Downloaded(path) = response else {
            panic!("expected downloaded file");
        };
        assert_eq!(PathBuf::from(path), target);
        assert_eq!(fs::read(&target)?, bytes);
        Ok(())
    }

    #[test]
    fn downloads_without_downloadfile_to_temp_cache() -> Result<()> {
        let bytes = b"cached image bytes".to_vec();
        let (address, server) = serve_once(bytes.clone(), "200 OK")?;
        let unique = format!(
            "webparser-download-{}-{}.png",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
        );
        let mut web = Web::parse(&Options::from([
            ("url".into(), format!("http://{address}/{unique}?v=1")),
            ("download".into(), "1".into()),
        ]))?;
        web.tick();
        let request = web.take_request(true).context("request")?;
        let response = request.fetch()?;
        server.join().unwrap();
        let Response::Downloaded(path) = response else {
            panic!("expected downloaded file");
        };
        let path = PathBuf::from(path);
        let cache = std::env::temp_dir().join("Rainmeter-Cache");
        assert_eq!(path.parent(), Some(cache.as_path()));
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some(unique.as_str())
        );
        assert_eq!(fs::read(&path)?, bytes);
        fs::remove_file(path)?;
        Ok(())
    }

    #[test]
    fn decodes_http_responses_with_codepage_and_utf16() -> Result<()> {
        let (address, server) = serve_once(b"<title>caf\xe9</title>".to_vec(), "200 OK")?;
        let mut web = Web::parse(&Options::from([
            ("url".into(), format!("http://{address}/latin")),
            ("codepage".into(), "1252".into()),
            ("regexp".into(), r"<title>(.*)</title>".into()),
        ]))?;
        web.tick();
        let request = web.take_request(true).context("request")?;
        let response = request.fetch()?;
        server.join().unwrap();
        let Response::Captures(captures) = response else {
            panic!("expected captures");
        };
        assert_eq!(captures[1], "café");

        let mut wide = vec![0xff, 0xfe];
        for unit in "<title>東京</title>".encode_utf16() {
            wide.extend_from_slice(&unit.to_le_bytes());
        }
        let (address, server) = serve_once(wide, "200 OK")?;
        let mut web = Web::parse(&Options::from([
            ("url".into(), format!("http://{address}/utf16")),
            ("codepage".into(), "1200".into()),
            ("regexp".into(), r"<title>(.*)</title>".into()),
        ]))?;
        web.tick();
        let request = web.take_request(true).context("request")?;
        let response = request.fetch()?;
        server.join().unwrap();
        let Response::Captures(captures) = response else {
            panic!("expected captures");
        };
        assert_eq!(captures[1], "東京");
        assert!(
            Web::parse(&Options::from([
                ("url".into(), "https://example.invalid/".into()),
                ("codepage".into(), "invalid".into()),
            ]))
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn decodes_file_urls_with_bom_and_explicit_codepage() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let utf16 = directory.path().join("utf16.txt");
        let mut bytes = vec![0xff, 0xfe];
        for unit in "東京".encode_utf16() {
            bytes.extend_from_slice(&unit.to_le_bytes());
        }
        fs::write(&utf16, bytes)?;
        let url = Url::from_file_path(&utf16).map_err(|()| anyhow::anyhow!("file URL"))?;
        let mut web = Web::parse(&Options::from([
            ("url".into(), url.to_string()),
            ("regexp".into(), "(.*)".into()),
        ]))?;
        web.tick();
        let request = web.take_request(false).context("request")?;
        let Response::Captures(captures) = request.fetch()? else {
            panic!("expected captures");
        };
        assert_eq!(captures[1], "東京");

        let latin = directory.path().join("latin.txt");
        fs::write(&latin, b"caf\xe9")?;
        let url = Url::from_file_path(&latin).map_err(|()| anyhow::anyhow!("file URL"))?;
        let mut web = Web::parse(&Options::from([
            ("url".into(), url.to_string()),
            ("codepage".into(), "1252".into()),
            ("regexp".into(), "(.*)".into()),
        ]))?;
        web.tick();
        let request = web.take_request(false).context("request")?;
        let Response::Captures(captures) = request.fetch()? else {
            panic!("expected captures");
        };
        assert_eq!(captures[1], "café");
        Ok(())
    }

    #[test]
    fn debug_mode_two_dumps_raw_response_and_uses_debug2file() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let logs = directory.path().join("logs");
        fs::create_dir_all(&logs)?;
        let body = vec![0x00, 0xff, 0x80, 0x41, 0x42];
        let (address, server) = serve_once(body.clone(), "200 OK")?;
        let mut web = Web::parse(&Options::from([
            ("url".into(), format!("http://{address}/dump")),
            ("debug".into(), "2".into()),
            ("debug2file".into(), "logs/dump.bin".into()),
            (
                "$skinpath".into(),
                directory.path().to_string_lossy().into_owned(),
            ),
            ("regexp".into(), "AB".into()),
        ]))?;
        web.tick();
        let request = web.take_request(true).context("request")?;
        let _ = request.fetch()?;
        server.join().unwrap();
        assert_eq!(fs::read(logs.join("dump.bin"))?, body);

        let (address, server) = serve_once(b"hello".to_vec(), "200 OK")?;
        let mut web = Web::parse(&Options::from([
            ("url".into(), format!("http://{address}/dump2")),
            ("debug".into(), "2".into()),
            (
                "$skinpath".into(),
                directory.path().to_string_lossy().into_owned(),
            ),
            ("regexp".into(), "(hello)".into()),
        ]))?;
        web.tick();
        let request = web.take_request(true).context("request")?;
        let _ = request.fetch()?;
        server.join().unwrap();
        assert_eq!(
            fs::read(directory.path().join("WebParserDump.txt"))?,
            b"hello"
        );
        Ok(())
    }

    #[test]
    fn number_conversion_format_uses_numeric_prefix_and_rejects_invalid_mode() -> Result<()> {
        let mut web = Web::parse(&Options::from([("url".into(), "[Parent]".into())]))?;
        assert!(web.apply(Some(&[" -12.5 ms".into()])));
        assert_eq!(web.number(), -12.5);
        let locale = Web::parse(&Options::from([
            ("url".into(), "[Parent]".into()),
            ("numberconversionformat".into(), "Locale".into()),
        ]))?;
        assert_eq!(locale.number(), 0.);
        assert!(
            Web::parse(&Options::from([
                ("url".into(), "[Parent]".into()),
                ("numberconversionformat".into(), "Bogus".into()),
            ]))
            .is_err()
        );
        Ok(())
    }
}
